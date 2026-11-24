use super::ProviderOAuthCredentialFence;
use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_domain_values::provider::quota as admin_provider_quota_pure;
use aether_domain_values::provider::redaction::admin_provider_upstream_metadata_safe_json;
use aether_contracts::{
    ContractError, ExecutionPlan, ExecutionResult, ExecutionTimeouts, ProxySnapshot, RequestBody,
    ResolvedTransportProfile, EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER,
};
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyOAuthCredentialFence, ProviderCatalogKeyOAuthRuntimeStateCasUpdate,
    ProviderCatalogKeyRuntimeMetadataUpdate, ProviderCatalogKeyStatusSnapshotUpdate,
    ProviderCatalogUpstreamMetadataNamespaceExpectation, StoredProviderCatalogEndpoint,
    StoredProviderCatalogKey,
};
use aether_gateway_handler_support::catalog::{
    sync_provider_key_oauth_status_snapshot, sync_provider_key_quota_status_snapshot,
};
use aether_provider_pool::{ProviderPoolQuotaRequestSpec, ProviderPoolService};
use aether_provider_transport::GatewayProviderTransportSnapshot as AdminGatewayProviderTransportSnapshot;
use aether_provider_transport::LocalOAuthRefreshError as AdminLocalOAuthRefreshError;
use chrono::{DateTime, Utc};
use tracing::warn;

// ---------------------------------------------------------------------------
// The two pure OAuth-context readings
// ---------------------------------------------------------------------------
//
// Both read a transport the host already handed over: one matches an enum it
// carries, the other walks its decrypted `auth_config`. Neither touches the host,
// so they are functions here rather than host methods.

/// The bearer header this transport would send, if it has one.
///
/// The host hands back the whole
/// [`LocalResolvedOAuthRequestAuth`](aether_provider_transport::LocalResolvedOAuthRequestAuth)
/// because the Kiro adapter wants a signed request rather than a header. Four of
/// the five quota families want the header, so the split lives here once.
mod auth;
pub use auth::*;
pub use aether_contracts::instant_from_unix_secs_or_now as now_instant;
mod quota_persist;
pub use quota_persist::*;
mod codex_reset;
pub use codex_reset::*;
pub(crate) use codex_reset::merge_codex_oauth_response_state;

/// Narrows a stored instant back to the epoch seconds the unfenced
/// `update_key_oauth_runtime_state` repository call still accepts.
fn instant_from_unix_secs(secs: u64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(i64::try_from(secs).unwrap_or(i64::MAX), 0)
        .unwrap_or(DateTime::<Utc>::UNIX_EPOCH)
}

const PROVIDER_QUOTA_DEFAULT_TIMEOUT_MS: u64 = 30_000;
const PROVIDER_QUOTA_PROXY_TIMEOUT_MS: u64 = 60_000;
const CODEX_QUOTA_PERSIST_CAS_MAX_ATTEMPTS: usize = 16;
const CODEX_RESET_HISTORY_LIMIT: usize = 64;
const CODEX_OAUTH_STATE_REQUEST_WATERMARK_KEY: &str =
    admin_provider_quota_pure::CODEX_OAUTH_STATE_REQUEST_WATERMARK_KEY;
const CODEX_OAUTH_STATE_REQUEST_WATERMARK_ID_KEY: &str =
    admin_provider_quota_pure::CODEX_OAUTH_STATE_REQUEST_WATERMARK_ID_KEY;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexAccountResetFence {
    pub unix_ms: u64,
    pub id: String,
    pub generation: u64,
}

/// What installing a reset fence did.
///
/// Not `#[cfg(test)]`, although the app's tests are its only caller today: the
/// state-machine tests live in the app (they need `AppState::new()`), and a
/// `cfg(test)` item in this crate is invisible to them — the crate is not built
/// with `cfg(test)` when the app's test binary links it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodexAccountResetFenceInstall {
    Owned(CodexAccountResetFence),
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexAccountResetReservation {
    pub idempotency_key: String,
    pub generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexAccountResetTerminal {
    pub idempotency_key: String,
    pub generation: u64,
    pub outcome: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodexAccountResetReserveResult {
    Reserved(CodexAccountResetReservation),
    Replay(CodexAccountResetTerminal),
    LegacyReplay,
    Busy(CodexAccountResetReservation),
    CredentialGenerationMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodexAccountResetCompleteResult {
    Activated(CodexAccountResetFence),
    Noop(CodexAccountResetTerminal),
    Replay(CodexAccountResetTerminal),
}

pub enum ProviderQuotaExecutionOutcome {
    Response(Box<ExecutionResult>),
    Failure(String),
}

pub fn default_provider_quota_execution_timeouts(
    proxy: Option<&ProxySnapshot>,
) -> ExecutionTimeouts {
    let timeout_ms = if proxy.is_some() {
        PROVIDER_QUOTA_PROXY_TIMEOUT_MS
    } else {
        PROVIDER_QUOTA_DEFAULT_TIMEOUT_MS
    };
    ExecutionTimeouts {
        connect_ms: Some(timeout_ms),
        read_ms: Some(timeout_ms),
        write_ms: Some(timeout_ms),
        pool_ms: Some(timeout_ms),
        total_ms: Some(timeout_ms),
        ..ExecutionTimeouts::default()
    }
}

pub fn resolve_provider_quota_execution_timeouts(
    configured: Option<ExecutionTimeouts>,
    proxy: Option<&ProxySnapshot>,
) -> ExecutionTimeouts {
    let defaults = default_provider_quota_execution_timeouts(proxy);
    let Some(mut timeouts) = configured else {
        return defaults;
    };
    timeouts.connect_ms = timeouts.connect_ms.or(defaults.connect_ms);
    timeouts.read_ms = timeouts.read_ms.or(defaults.read_ms);
    timeouts.write_ms = timeouts.write_ms.or(defaults.write_ms);
    timeouts.pool_ms = timeouts.pool_ms.or(defaults.pool_ms);
    timeouts.total_ms = timeouts.total_ms.or(defaults.total_ms);
    timeouts.first_byte_ms = timeouts.first_byte_ms.or(defaults.first_byte_ms);
    timeouts
}

pub fn provider_auto_remove_banned_keys(config: Option<&serde_json::Value>) -> bool {
    admin_provider_quota_pure::provider_auto_remove_banned_keys(config)
}

pub fn provider_auto_remove_quota_exhausted_keys(config: Option<&serde_json::Value>) -> bool {
    admin_provider_quota_pure::provider_auto_remove_quota_exhausted_keys(config)
}

pub fn should_auto_remove_oauth_invalid_key(
    key: &StoredProviderCatalogKey,
    candidate_reason: Option<&str>,
    access_token_invalid_proven: bool,
    now_unix_secs: u64,
) -> bool {
    admin_provider_quota_pure::should_auto_remove_oauth_invalid_key(
        key,
        candidate_reason,
        access_token_invalid_proven,
        now_unix_secs,
    )
}

pub async fn persist_quota_oauth_refresh_failure_state<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    transport: &AdminGatewayProviderTransportSnapshot,
    err: &AdminLocalOAuthRefreshError,
) -> Result<bool, ContractError> {
    let AdminLocalOAuthRefreshError::HttpStatus {
        status_code,
        body_excerpt,
        ..
    } = err
    else {
        return Ok(false);
    };
    if !matches!(*status_code, 400 | 401 | 403) {
        return Ok(false);
    }
    state
        .persist_local_oauth_refresh_failure_state(transport, *status_code, body_excerpt, false)
        .await
}

pub async fn quota_key_auto_removed<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
) -> Result<bool, ContractError> {
    if key_id.trim().is_empty() {
        return Ok(false);
    }
    Ok(state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await?
        .is_empty())
}

pub fn oauth_refresh_auto_removed_result(key: &StoredProviderCatalogKey) -> serde_json::Value {
    serde_json::json!({
        "key_id": key.id,
        "key_name": key.name,
        "status": "auto_removed",
        "message": "OAuth refresh 失败且凭证已不可用，已自动删除",
        "auto_removed": true,
    })
}

pub fn normalize_string_id_list(values: Option<Vec<String>>) -> Option<Vec<String>> {
    admin_provider_quota_pure::normalize_string_id_list(values)
}

pub fn provider_type_supports_quota_refresh(provider_type: &str) -> bool {
    ProviderPoolService::with_builtin_adapters().supports_quota_refresh(provider_type)
}

pub fn unsupported_provider_quota_refresh_message(provider_type: &str) -> String {
    ProviderPoolService::with_builtin_adapters().quota_refresh_unsupported_message(provider_type)
}

pub fn provider_quota_refresh_endpoint_for_provider(
    provider_type: &str,
    endpoints: &[StoredProviderCatalogEndpoint],
    include_inactive: bool,
) -> Option<StoredProviderCatalogEndpoint> {
    ProviderPoolService::with_builtin_adapters().quota_refresh_endpoint_for_provider(
        provider_type,
        endpoints,
        include_inactive,
    )
}

pub fn provider_quota_refresh_missing_endpoint_message(provider_type: &str) -> String {
    ProviderPoolService::with_builtin_adapters()
        .quota_refresh_missing_endpoint_message(provider_type)
}

fn merge_upstream_metadata(
    current: Option<&serde_json::Value>,
    updates: &serde_json::Value,
) -> serde_json::Value {
    let mut merged = current
        .and_then(serde_json::Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(update_object) = updates.as_object() {
        for (key, value) in update_object {
            let mut next = value.clone();
            if let (Some(current_namespace), Some(next_namespace)) = (
                merged.get(key).and_then(serde_json::Value::as_object),
                next.as_object_mut(),
            ) {
                let mut combined = current_namespace.clone();
                combined.extend(next_namespace.clone());
                next = serde_json::Value::Object(combined);
            }
            merged.insert(key.clone(), next);
        }
    }
    serde_json::Value::Object(merged)
}

pub fn extract_execution_error_message(result: &ExecutionResult) -> Option<String> {
    admin_provider_quota_pure::extract_execution_error_message(result)
}

fn extract_execution_error_detail(result: &ExecutionResult) -> Option<String> {
    admin_provider_quota_pure::extract_execution_error_detail(result)
}

pub fn quota_refresh_success_invalid_state(
    key: &StoredProviderCatalogKey,
) -> (Option<DateTime<Utc>>, Option<String>) {
    admin_provider_quota_pure::quota_refresh_success_invalid_state(key)
}

fn provider_quota_url_has_allowed_origin(provider_name: &str, value: &str) -> bool {
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port_or_known_default() != Some(443)
    {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };

    match provider_name.trim().to_ascii_lowercase().as_str() {
        "antigravity" => matches!(
            host,
            "cloudcode-pa.googleapis.com"
                | "daily-cloudcode-pa.googleapis.com"
                | "daily-cloudcode-pa.sandbox.googleapis.com"
        ),
        "claude_code" => host == "api.anthropic.com",
        "codex" => host == "chatgpt.com",
        "xai" => host == "cli-chat-proxy.grok.com",
        "kiro" => kiro_quota_host_is_allowed(host),
        _ => false,
    }
}

fn kiro_quota_host_is_allowed(host: &str) -> bool {
    let Some(region) = host
        .strip_prefix("q.")
        .and_then(|host| host.strip_suffix(".amazonaws.com"))
    else {
        return false;
    };
    !region.is_empty()
        && region
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && region
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && region
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
}

#[cfg(test)]
mod tests {
    use super::{force_provider_quota_redirects_disabled, provider_quota_url_has_allowed_origin};
    use aether_contracts::EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER;

    // The other 19 tests that used to live in `quota/shared_tests.rs` stayed in
    // the app: every one of them needs `AppState::new()`, the testkit's in-memory
    // provider-catalog repository and the development key ring to drive the reset
    // state machine end to end. These three read nothing, so they moved with the
    // two functions they cover.

    #[test]
    fn quota_plans_cannot_enable_redirects_through_header_overrides() {
        let mut headers = std::collections::BTreeMap::from([
            (
                "X-Aether-Execution-Follow-Redirects".to_string(),
                "true".to_string(),
            ),
            ("authorization".to_string(), "Bearer secret".to_string()),
        ]);

        force_provider_quota_redirects_disabled(&mut headers);

        // The quota probe must never follow a redirect: the origin policy was
        // checked against the URL it built, not against wherever the upstream
        // would send it next — and the redirect would carry the credential.
        assert_eq!(
            headers
                .get(EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER)
                .map(String::as_str),
            Some("false")
        );
        // Exactly one such header, whatever the caller sent: a leftover
        // differently-cased copy would be a second, contradicting instruction.
        assert_eq!(
            headers
                .keys()
                .filter(|name| {
                    name.eq_ignore_ascii_case(EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER)
                })
                .count(),
            1
        );
        assert_eq!(
            headers.get("authorization").map(String::as_str),
            Some("Bearer secret")
        );
    }

    #[test]
    fn quota_origin_policy_accepts_only_provider_owned_https_origins() {
        for (provider_name, url) in [
            (
                "antigravity",
                "https://cloudcode-pa.googleapis.com/v1internal:fetchAvailableModels",
            ),
            (
                "antigravity",
                "https://daily-cloudcode-pa.googleapis.com/v1internal:fetchAvailableModels",
            ),
            (
                "antigravity",
                "https://daily-cloudcode-pa.sandbox.googleapis.com/v1internal:fetchAvailableModels",
            ),
            ("claude_code", "https://api.anthropic.com/api/oauth/usage"),
            ("codex", "https://chatgpt.com/backend-api/wham/usage"),
            ("xai", "https://cli-chat-proxy.grok.com/v1/billing"),
            ("kiro", "https://q.us-east-1.amazonaws.com/getUsageLimits"),
            ("kiro", "https://q.eu-west-1.amazonaws.com/getUsageLimits"),
        ] {
            assert!(
                provider_quota_url_has_allowed_origin(provider_name, url),
                "expected {provider_name} quota URL to be accepted: {url}"
            );
        }
    }

    #[test]
    fn quota_origin_policy_rejects_ssrf_and_credential_redirect_origins() {
        for (provider_name, url) in [
            // Plaintext: the credential would cross the wire in clear.
            ("codex", "http://chatgpt.com/backend-api/wham/usage"),
            // A non-default port is a different origin than the one the provider
            // publishes, and the policy pins 443.
            ("codex", "https://chatgpt.com:8443/backend-api/wham/usage"),
            // Userinfo would be echoed into logs and into the `Host` framing.
            (
                "claude_code",
                "https://user:password@api.anthropic.com/api/oauth/usage",
            ),
            // One provider's URL presented as another's.
            ("claude_code", "https://chatgpt.com/backend-api/wham/usage"),
            ("codex", "https://api.anthropic.com/api/oauth/usage"),
            // A suffix that merely *contains* an allowed host.
            (
                "codex",
                "https://chatgpt.com.evil.test/backend-api/wham/usage",
            ),
            // Kiro's per-region host has to be a real AWS region label.
            ("kiro", "https://q..amazonaws.com/getUsageLimits"),
            ("kiro", "https://q.us_east_1.amazonaws.com/getUsageLimits"),
            ("kiro", "https://q.-us-east-1.amazonaws.com/getUsageLimits"),
            ("kiro", "https://evil.test/getUsageLimits"),
            // A provider with no quota API has no allowed origin either.
            ("unknown", "https://chatgpt.com/backend-api/wham/usage"),
        ] {
            assert!(
                !provider_quota_url_has_allowed_origin(provider_name, url),
                "expected {provider_name} quota URL to be rejected: {url}"
            );
        }
    }
}
