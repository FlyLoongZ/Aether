//! The capabilities this module needs from the process it runs in.
//!
//! `H` is a generic; the only implementor is the gateway's `AppState`. Anything
//! reachable through `data()` or `runtime()` is not here. What remains is what
//! those handles cannot express: the transport-snapshot cache (single-flight,
//! revalidated in the background), credential fences that need the key ring and a
//! compare-and-swap, catalog reads that decrypt stale envelopes, and writes that
//! invalidate the host's routing, health and transport snapshots.
//!
//! Every fallible method returns [`ContractError`], converted once by the app's
//! `impl` with `GatewayError::into_contract_error`, so a client-visible
//! `Client { status, message }` is never flattened into a 500.

use std::time::Duration;

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveStateUpdate, ProviderCatalogKeyHealthStateUpdate,
    ProviderCatalogKeyRuntimeMetadataUpdate, StoredProviderCatalogKey,
    StoredProviderCatalogProvider,
};
use aether_gateway_data::GatewayDataState;
use aether_provider_transport::GatewayProviderTransportSnapshot;
use aether_runtime_state::RuntimeState;
use aether_scheduler_core::SchedulerAffinityTarget;

/// What `orchestration` cannot resolve from `&dyn` data/runtime handles alone.
/// `Send + Sync` because [`crate::effects::spawn_local_oauth_success_effect`]
/// moves the host into a `tokio::spawn`, and the trait bound is the only place
/// that requirement can be stated once.
pub trait OrchestrationHost: Send + Sync {
    /// The data-layer facade: repositories and request-scoped reads.
    fn data(&self) -> &GatewayDataState;

    /// The runtime-state backends (cache / queue / lock).
    fn runtime(&self) -> &RuntimeState;

    // ---------------------------------------------------------------------
    // 1. Transport snapshot
    // ---------------------------------------------------------------------

    /// The cached, credential-opened transport snapshot for one catalog triple.
    ///
    /// Cached and single-flight in the host: the effects path asks for the same
    /// triple several times per attempt.
    fn read_provider_transport_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. Credential fences
    // ---------------------------------------------------------------------

    /// The stored `encrypted_auth_config` iff the transport's decrypted
    /// credential still matches the stored row; `None` means "stale generation".
    fn capture_provider_transport_auth_config_fence<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a;

    /// Mark the transport's credential OAuth-invalid, fenced on the generation
    /// the request was sent with. `false` means the fence rejected the write.
    fn mark_provider_transport_oauth_invalid_fenced<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
        invalid_reason: &'a str,
        request_started_at_unix_ms: Option<u64>,
        request_order_id: Option<&'a str>,
        observed_credential_generation: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Record a fenced OAuth success, so a rotated credential keeps its
    /// generation. `false` means the fence rejected the write.
    fn mark_provider_transport_oauth_success_fenced<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
        request_started_at_unix_ms: Option<u64>,
        request_order_id: Option<&'a str>,
        observed_credential_generation: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Catalog reads that open credentials
    // ---------------------------------------------------------------------

    fn read_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    fn read_provider_catalog_providers_by_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 4. Writes that invalidate host caches
    // ---------------------------------------------------------------------

    /// Compare-and-swap one key's learned adaptive state; `false` means the row
    /// moved and the runtime snapshots were dropped for the retry.
    fn compare_and_update_provider_catalog_key_adaptive_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyAdaptiveStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Compare-and-swap one key's health/circuit snapshots; `false` means the row
    /// moved and the health-sensitive caches were dropped.
    fn compare_and_update_provider_catalog_key_health_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyHealthStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Write one upstream-metadata namespace; `false` is a namespace CAS conflict,
    /// after which the transport snapshots have already been dropped.
    fn update_provider_catalog_key_runtime_metadata<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyRuntimeMetadataUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// The scheduler-affinity entry under `cache_key`, if it is younger than
    /// `ttl` and was written under the current epoch.
    fn read_scheduler_affinity_target(
        &self,
        cache_key: &str,
        ttl: Duration,
    ) -> Option<SchedulerAffinityTarget>;

    /// Store a scheduler-affinity entry, but only while the epoch still matches
    /// `expected_epoch`. `false` means the write was dropped as stale.
    fn remember_scheduler_affinity_target_for_epoch(
        &self,
        cache_key: &str,
        target: SchedulerAffinityTarget,
        ttl: Duration,
        expected_epoch: Option<u64>,
    ) -> bool;

    /// Drop one scheduler-affinity entry; `true` when it was present.
    fn remove_scheduler_affinity_cache_entry(&self, cache_key: &str) -> bool;
}

/// `DataLayerError` → `ContractError`.
///
/// Thin alias over the `From<DataLayerError> for ContractError` impl that
/// `aether-data-contracts` already provides (every variant becomes `Internal`,
/// payload preserved). Kept under this name because the crate's call sites spell
/// it `.map_err(data_layer_error)`, and both the data layer and the runtime state
/// flatten every failure into `DataLayerError`.
pub fn data_layer_error(err: aether_data_contracts::DataLayerError) -> ContractError {
    err.into()
}

// -------------------------------------------------------------------------
// The host's runtime-KV wrappers, re-expressed over `runtime()`
// -------------------------------------------------------------------------

/// `AppState::runtime_kv_setex`: a runtime KV write with a TTL.
pub async fn runtime_kv_setex<H: OrchestrationHost>(
    state: &H,
    key: &str,
    value: &str,
    ttl_seconds: u64,
) -> Result<(), ContractError> {
    state
        .runtime()
        .kv_set(
            key,
            value.to_string(),
            Some(Duration::from_secs(ttl_seconds)),
        )
        .await
        .map_err(data_layer_error)
}

/// `AppState::runtime_kv_exists`: whether the runtime KV holds `key`.
pub async fn runtime_kv_exists<H: OrchestrationHost>(
    state: &H,
    key: &str,
) -> Result<bool, ContractError> {
    state
        .runtime()
        .kv_exists(key)
        .await
        .map_err(data_layer_error)
}

/// `AppState::cache_set_string_with_ttl`.
/// Byte-identical to [`runtime_kv_setex`]; the app kept two names, and keeping
/// both kept its call sites readable.
pub async fn cache_set_string_with_ttl<H: OrchestrationHost>(
    state: &H,
    key: &str,
    value: &str,
    ttl_seconds: u64,
) -> Result<(), ContractError> {
    runtime_kv_setex(state, key, value, ttl_seconds).await
}

/// `AppState::cache_delete_key`.
pub async fn cache_delete_key<H: OrchestrationHost>(
    state: &H,
    key: &str,
) -> Result<(), ContractError> {
    state
        .runtime()
        .kv_delete(key)
        .await
        .map(|_| ())
        .map_err(data_layer_error)
}
