//! App-side shim and host port implementation for the OAuth HTTP executor.
//!
//! The executor itself now lives in `aether-oauth` as
//! `aether_oauth::gateway::http_executor`. It cannot name `AppState`, so its
//! only host coupling — running a provider account operation through the
//! gateway's execution pipeline — is expressed as the
//! [`ExecutionRuntimeHost`] port. This file is the one place where that port
//! meets the gateway:
//!
//! * [`ExecutionRuntimeHost`] is implemented for `AppState` on top of
//!   `AppState::execute_execution_runtime_sync_plan`, which is the same entry
//!   point every other admin-side synchronous upstream call uses.
//!
//! Every fallible port method maps `GatewayError` onto
//! `aether_contracts::ContractError` with `GatewayError::into_contract_error()`,
//! which is a lossless match. The reverse conversion lives in `crate::error` as
//! `impl From<ContractError> for GatewayError`. The crate maps back with a
//! variant match rather than `to_string()`, because `ContractError`'s `Display`
//! collapses `Internal(_)` to `"internal error"`.
//!
//! [`GatewayOAuthHttpExecutor`] stays a thin wrapper. `aether-oauth` owns the
//! generic `GatewayOAuthHttpExecutor<H>`; the app still needs the two
//! constructors its callers use — `new(AdminAppState<'_>)` (admin provider OAuth
//! flows, eight call sites) and `from_app(&AppState)` (the public identity
//! callback, one call site). Keeping them here leaves every existing
//! `crate::oauth::GatewayOAuthHttpExecutor::…` call site untouched, and keeps
//! `AdminAppState` (an app-only borrow of `AppState`) out of the crate.

use aether_contracts::{ContractError, ExecutionPlan, ExecutionResult};
use aether_oauth::core::OAuthError;
use aether_oauth::gateway::ExecutionRuntimeHost;
use aether_oauth::gateway::GatewayOAuthHttpExecutor as CrateGatewayOAuthHttpExecutor;
use aether_oauth::network::{OAuthHttpExecutor, OAuthHttpRequest, OAuthHttpResponse};
use async_trait::async_trait;

use crate::admin_api::AdminAppState;
use crate::{AppState, GatewayError};

/// Provider account OAuth operations run through the gateway execution
/// pipeline, exactly like any other upstream call.
///
/// That is deliberate: an OAuth token refresh must honour the resolved proxy
/// node, the transport profile, the scoped body limits, the retry/failover
/// rules, and the execution telemetry. None of that is reachable from
/// `aether-oauth`, and a bespoke `reqwest` call cannot reproduce it.
#[async_trait]
impl ExecutionRuntimeHost for AppState {
    async fn execute_sync_plan(
        &self,
        plan: &ExecutionPlan,
    ) -> Result<ExecutionResult, ContractError> {
        crate::execution_runtime::execute_execution_runtime_sync_plan(self, None, plan)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    /// Whether a provider token URL was registered by this test process as a
    /// loopback endpoint.
    ///
    /// Only the test build can answer yes, and only for a URL that (a) matches
    /// a registered override on the same loopback origin and path prefix and
    /// (b) is not shadowed by a configured remote execution runtime, which
    /// would otherwise have to reach the in-process test server. Production
    /// hosts never bypass the pipeline, which is why the trait default is
    /// `false`.
    fn is_trusted_local_endpoint(&self, url: &str) -> bool {
        #[cfg(test)]
        {
            trusted_local_endpoint_override(self, url)
        }
        #[cfg(not(test))]
        {
            let _ = url;
            false
        }
    }
}

/// The test-build body of [`ExecutionRuntimeHost::is_trusted_local_endpoint`].
#[cfg(test)]
fn trusted_local_endpoint_override(state: &AppState, url: &str) -> bool {
    if state.execution_runtime_override_base_url().is_some() {
        return false;
    }
    let Ok(target) = reqwest::Url::parse(url) else {
        return false;
    };
    state
        .provider_oauth_token_url_overrides
        .lock()
        .expect("provider oauth token URL overrides should lock")
        .values()
        .any(|override_url| test_loopback_override_allows_url(override_url, &target))
}

/// Thin wrapper over the crate executor that keeps the app's constructors.
#[derive(Clone)]
pub(crate) struct GatewayOAuthHttpExecutor {
    inner: CrateGatewayOAuthHttpExecutor<AppState>,
}

impl GatewayOAuthHttpExecutor {
    /// Admin provider OAuth flows: the executor owns a cloned `AppState`, so the
    /// `AdminAppState` borrow does not have to outlive the request.
    pub(crate) fn new(state: AdminAppState<'_>) -> Self {
        Self {
            inner: CrateGatewayOAuthHttpExecutor::new(state.cloned_app()),
        }
    }

    /// Public identity OAuth flows, which already hold an `AppState`.
    pub(crate) fn from_app(app: &AppState) -> Self {
        Self {
            inner: CrateGatewayOAuthHttpExecutor::new(app.clone()),
        }
    }
}

#[async_trait]
impl OAuthHttpExecutor for GatewayOAuthHttpExecutor {
    async fn execute(&self, request: OAuthHttpRequest) -> Result<OAuthHttpResponse, OAuthError> {
        self.inner.execute(request).await
    }
}

/// Whether a registered token-URL override permits `target`.
///
/// The override has to name the same origin, and the target either equals it or
/// extends its path with a further segment. Credentials, a query, and a fragment
/// in the override mean "exact URL only", because a prefix match over those
/// would accept a broader URL than the test registered.
#[cfg(test)]
fn test_loopback_override_allows_url(override_url: &str, target: &reqwest::Url) -> bool {
    use std::net::IpAddr;

    let Ok(registered) = reqwest::Url::parse(override_url) else {
        return false;
    };
    let Some(target_ip) = target
        .host_str()
        .and_then(|host| host.parse::<IpAddr>().ok())
        .filter(|address| address.is_loopback())
    else {
        return false;
    };
    let same_origin = registered.scheme() == target.scheme()
        && registered
            .host_str()
            .and_then(|host| host.parse::<IpAddr>().ok())
            == Some(target_ip)
        && registered.port_or_known_default() == target.port_or_known_default();
    if !same_origin || registered.query().is_some() || registered.fragment().is_some() {
        return registered == *target;
    }

    let registered_path = registered.path().trim_end_matches('/');
    registered == *target
        || registered_path.is_empty()
        || target
            .path()
            .strip_prefix(registered_path)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use aether_oauth::gateway::ExecutionRuntimeHost;

    #[test]
    fn test_loopback_policy_requires_a_registered_loopback_origin_and_path() {
        let app = crate::AppState::new()
            .expect("gateway state should build")
            .with_provider_oauth_token_url_for_tests("codex", "http://127.0.0.1:32123/oauth")
            .with_provider_oauth_token_url_for_tests("bad", "http://10.0.0.1/token");

        assert!(app.is_trusted_local_endpoint("http://127.0.0.1:32123/oauth/token"));
        assert!(!app.is_trusted_local_endpoint("http://127.0.0.1:32123/oauth2/token"));
        assert!(!app.is_trusted_local_endpoint("http://127.0.0.1:32124/oauth/token"));
        assert!(!app.is_trusted_local_endpoint("http://10.0.0.1/token"));
    }

    #[test]
    fn unregistered_endpoints_are_never_trusted_local() {
        let app = crate::AppState::new().expect("gateway state should build");

        assert!(!app.is_trusted_local_endpoint("https://oauth.example.test/token"));
        assert!(!app.is_trusted_local_endpoint("http://127.0.0.1:32123/token"));
        assert!(!app.is_trusted_local_endpoint("not a url"));
    }
}
