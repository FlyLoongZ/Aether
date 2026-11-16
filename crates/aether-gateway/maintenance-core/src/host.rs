//! What a maintenance worker needs from the process it runs in.
//!
//! Two handles, deliberately: every worker in this crate walks the data layer and
//! keeps its cursors in the runtime KV store. A method per query would make this
//! trait a copy of the data layer's surface — the survey that led here counted
//! five candidate ports, and four of them were reads that `data()` already
//! answers.

use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogProvider,
};
use aether_gateway_data::GatewayDataState;
use aether_provider_transport::{
    CachedOAuthEntry, GatewayProviderTransportSnapshot, LocalOAuthRefreshError,
    LocalResolvedOAuthRequestAuth,
};
use aether_runtime_state::RuntimeState;
use async_trait::async_trait;

#[async_trait]
pub trait MaintenanceHost {
    fn data(&self) -> &GatewayDataState;
    fn runtime_state(&self) -> &RuntimeState;

    /// The cached transport read. It is a host capability rather than a data-layer
    /// call because the app wraps it in `ProviderTransportSnapshotCache` with a
    /// background refresh; the plain read is [`Self::data`].
    async fn read_provider_transport_snapshot(
        &self,
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
    ) -> Result<Option<GatewayProviderTransportSnapshot>, ContractError>;

    /// Read the catalogue rows *and* open their sealed proxy credentials. The
    /// plain read is [`Self::data`]; opening needs the key ring, which is why it
    /// is a host method rather than a data-layer call.
    async fn read_provider_catalog_providers_by_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogProvider>, ContractError>;

    async fn read_provider_catalog_endpoints_by_ids(
        &self,
        endpoint_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, ContractError>;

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
