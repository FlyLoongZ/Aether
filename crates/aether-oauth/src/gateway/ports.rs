//! Ports the identity OAuth state store and the proxy resolver need from the host.
//!
//! Both pieces call host methods the app owns, but the app depends on this crate, so the
//! crate cannot name `AppState`. The facts it needs are two narrow traits instead.
//!
//! Deliberately minimal, and every method is non-generic so an `Arc<dyn OAuthStateKv>` (or
//! any other dyn use) stays possible.

use aether_contracts::{ContractError, ExecutionPlan, ExecutionResult, ProxySnapshot};
use async_trait::async_trait;

/// Short-lived key/value storage holding the pending identity OAuth state.
///
/// The gateway implementation delegates to `AppState::runtime_kv_get`,
/// `runtime_kv_getdel` and `runtime_kv_setex`. The TTL is part of the write method
/// rather than a caller-side concern, because the app's KV wrapper only exposes an
/// expiring write: a state record that outlived its TTL would be a nonce that can never
/// be replayed but that still occupies storage.
#[async_trait]
pub trait OAuthStateKv: Send + Sync {
    async fn kv_get(&self, key: &str) -> Result<Option<String>, ContractError>;

    /// Read and delete in one step.
    ///
    /// Consumption must be atomic: the callback nonce is single-use, so a
    /// read-then-delete pair would let two concurrent callbacks both observe
    /// the record and both proceed.
    async fn kv_getdel(&self, key: &str) -> Result<Option<String>, ContractError>;

    async fn kv_setex(&self, key: &str, value: &str, ttl_seconds: u64)
        -> Result<(), ContractError>;
}

/// The runtime secret envelope used to seal the stored state.
///
/// Both methods return `None` instead of an error on purpose: the gateway implementation
/// logs the failure with the purpose family only, never the ciphertext. Callers must treat
/// `None` as "cannot open", not as "empty".
///
/// Opening must try the current root key and the previous one, because the state record
/// may have been written immediately before a key rotation.
pub trait OAuthStateSecretSealer: Send + Sync {
    fn seal_secret(&self, purpose: &str, plaintext: &str) -> Option<String>;

    /// Open `stored` under `purpose`.
    ///
    /// Implementations must bind the ciphertext to the purpose, otherwise a
    /// record sealed for one nonce could be replayed under another.
    fn open_secret(&self, purpose: &str, stored: &str) -> Option<String>;
}

/// Proxy resolution for OAuth network contexts.
///
/// The gateway implements this for `AppState`, where identity login and bind flows resolve
/// the system proxy node, and for `AdminAppState<'_>`, where admin provider OAuth
/// operations additionally accept a temporary proxy node id and a per-operation
/// configured proxy.
#[async_trait]
pub trait OAuthProxyResolver: Send + Sync {
    async fn resolve_system_proxy_snapshot(&self) -> Option<ProxySnapshot>;

    /// Resolve the proxy described by a provider's raw `proxy` config object.
    ///
    /// `None` means "no usable proxy"; a returned snapshot may itself be an
    /// unavailable proxy marker carrying a `reason`.
    async fn resolve_configured_proxy_snapshot(
        &self,
        raw: Option<&serde_json::Value>,
    ) -> Option<ProxySnapshot>;

    async fn resolve_proxy_node_snapshot(&self, node_id: Option<&str>) -> Option<ProxySnapshot>;
}

/// Where a provider-operation OAuth request is actually executed.
///
/// A `ProviderOperationProxy` OAuth request is not sent by this crate: it has to go through
/// the host execution pipeline so it picks up the same proxy resolution, transport profile,
/// body limits, retries and telemetry as any other upstream call. That pipeline owns host
/// state (candidate tables, proxy node budgets, metrics, the direct-client cache), so the
/// crate cannot run it; this port is the single entry point it needs.
///
/// This is deliberately the only execution-related method here. Everything else the
/// executor needs while building a plan, the scoped response-body limit header and base64
/// body bounds, is pure and lives in [`super::execution_limits`], not on the host.
#[async_trait]
pub trait ExecutionRuntimeHost: Send + Sync {
    /// Execute `plan` synchronously and return the fully buffered result.
    ///
    /// A failed execution is an OAuth transport failure for the caller; the
    /// `ContractError` payload is preserved rather than stringified, because the
    /// gateway's own error type carries a status and message the app must be
    /// able to rebuild.
    async fn execute_sync_plan(
        &self,
        plan: &ExecutionPlan,
    ) -> Result<ExecutionResult, ContractError>;

    /// Whether `url` is an endpoint this host registered as a local endpoint, so the
    /// executor must connect to it directly instead of routing it through the execution
    /// pipeline.
    ///
    /// The default is `false`, the only correct answer in production: a provider-configured
    /// URL is never trusted enough to skip the execution pipeline. The gateway overrides it
    /// in its test build for loopback token URLs it registered itself, where the remote
    /// execution runtime cannot reach the in-process test server.
    fn is_trusted_local_endpoint(&self, url: &str) -> bool {
        let _ = url;
        false
    }
}
