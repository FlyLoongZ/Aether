//! What a maintenance worker needs from the process it runs in.
//!
//! Every method is named after the *decision* it serves, not after the table it
//! reads. An earlier version of this trait exposed `data() -> &GatewayDataState`
//! and let the workers call whatever they liked on it — one method, no leaks in
//! this file, and it put the data layer's whole surface inside the crate. That is
//! what Cockburn calls weak conformance: the port compiles, but the app still
//! knows there is a database. The list below is the strong version: fourteen
//! methods, none of which names a data-layer type.

use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
    StoredProviderCatalogKeyMaintenanceSummary, StoredProviderCatalogProvider,
};
use aether_provider_transport::{
    CachedOAuthEntry, GatewayProviderTransportSnapshot, LocalOAuthRefreshError,
    LocalResolvedOAuthRequestAuth,
};
use aether_runtime_state::RuntimeState;
use async_trait::async_trait;

#[async_trait]
pub trait MaintenanceHost {
    fn runtime_state(&self) -> &RuntimeState;

    // ---- capability gates -------------------------------------------------
    //
    // The workers ask these before doing anything: a process booted without a
    // catalogue reader should idle, not fail.

    fn catalog_readable(&self) -> bool;
    fn catalog_writable(&self) -> bool;

    /// A stored system-config boolean, with the worker's default for a missing key.
    async fn system_config_bool(&self, key: &str, default: bool) -> Result<bool, ContractError>;

    /// Foreground requests the process is serving right now.
    ///
    /// Stats aggregation defers while this is non-zero, so it needs a live count
    /// rather than a flag: the loop reads it once per burst.
    fn foreground_requests_in_flight(&self) -> usize;

    // ---- catalogue reads --------------------------------------------------

    async fn catalog_providers(
        &self,
        active_only: bool,
    ) -> Result<Vec<StoredProviderCatalogProvider>, ContractError>;

    /// One row per active key, carrying only the identity the scorer pages over.
    async fn catalog_key_summaries(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKeyMaintenanceSummary>, ContractError>;

    async fn catalog_keys_by_ids(
        &self,
        key_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, ContractError>;

    async fn catalog_keys_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, ContractError>;

    async fn catalog_endpoints_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, ContractError>;

    /// Read the catalogue rows *and* open their sealed proxy credentials. Opening
    /// needs the key ring, which is why it is a host method and not a read.
    async fn read_provider_catalog_providers_by_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogProvider>, ContractError>;

    async fn read_provider_catalog_endpoints_by_ids(
        &self,
        endpoint_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, ContractError>;

    // ---- the transport snapshot -------------------------------------------

    /// The cached transport read: the app wraps it in
    /// `ProviderTransportSnapshotCache` with a background refresh, so it is not a
    /// plain catalogue read.
    async fn read_provider_transport_snapshot(
        &self,
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
    ) -> Result<Option<GatewayProviderTransportSnapshot>, ContractError>;

    // ---- OAuth refresh ----------------------------------------------------

    /// Refresh one account's OAuth entry, taking the distributed refresh lock.
    async fn force_local_oauth_refresh_entry(
        &self,
        transport: &GatewayProviderTransportSnapshot,
    ) -> Result<Option<CachedOAuthEntry>, LocalOAuthRefreshError>;

    async fn resolve_local_oauth_request_auth(
        &self,
        transport: &GatewayProviderTransportSnapshot,
    ) -> Result<Option<LocalResolvedOAuthRequestAuth>, ContractError>;
}
