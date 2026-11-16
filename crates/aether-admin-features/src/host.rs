//! The capabilities this family needs from the process it runs in.
//!
//! The rule: anything reachable through [`AdminHostCore::data`] or
//! [`AdminHostCore::runtime`] does not go here; the transport helpers this family
//! calls are pure `aether-provider-transport` functions, not ports.
//! What remains is what only the process can answer. The transport snapshot is cached,
//! envelope-opened and carries the global format-conversion override, so `data()`'s uncached
//! lookalike is a different answer; the proxy resolution walks the node catalogue and decrypts
//! a node password; the execution plan needs the process's runtime; and the provider-delete task
//! spawns a worker holding an owned `AppState`. [`BackgroundTaskJournal`] is a supertrait because
//! `AppState` already implements it.

use std::future::Future;

use aether_admin_api::AdminHostCore;
use aether_contracts::{ContractError, ExecutionPlan, ExecutionResult, ProxySnapshot};
use aether_provider_transport::GatewayProviderTransportSnapshot;
use aether_task_runtime::BackgroundTaskJournal;

/// A data-layer failure, in the contract's vocabulary.
///
/// Shared from `aether-admin-observability` rather than copied: every family in this tree
/// flattens a `DataLayerError` into `ContractError::Internal` the same way.
pub use aether_admin_observability::host::data_layer_error;

/// What `features` cannot get from `AdminHostCore::data()`, `runtime()` or
/// `aether-provider-transport`. `AdminHostCore` and `BackgroundTaskJournal` are
/// supertraits, so one bound (`H: FeaturesHost`) implies all three. Errors are
/// [`ContractError`].
pub trait FeaturesHost: AdminHostCore + BackgroundTaskJournal {
    /// The one credential-scoped transport snapshot this process is using.
    ///
    /// Cached, envelope-opened and carrying the global format-conversion override,
    /// which `data()`'s lookalike omits. `Ok(None)` means a row is gone.
    fn read_provider_transport_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a;

    /// The proxy one request through `transport` must use. `None` and an `unavailable`
    /// snapshot are different answers, both rendered into the execution plan, so the resolver
    /// decides: a crate-side copy would have to re-derive the precedence between key,
    /// endpoint, provider and system proxies.
    fn resolve_transport_proxy_snapshot<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a;

    /// Run one plan against this process's execution runtime, synchronously.
    ///
    /// The runtime URL, the transport backend and the retry policy are all process
    /// configuration, so nothing below the app can name that runtime.
    fn execute_execution_runtime_sync_plan<'a>(
        &'a self,
        trace_id: Option<&'a str>,
        plan: &'a ExecutionPlan,
    ) -> impl Future<Output = Result<ExecutionResult, ContractError>> + Send + 'a;

    /// Queue one provider-delete background task; `Ok(None)` means no such provider.
    /// Only the app can name the host the spawned worker clones, and the reserved entry is
    /// the process's own `LocalProviderDeleteTaskState`. `created_by` is carried verbatim.
    fn submit_provider_delete_task<'a>(
        &'a self,
        provider_id: &'a str,
        created_by: Option<&'a str>,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a;
}
