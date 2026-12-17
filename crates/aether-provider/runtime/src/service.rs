use std::collections::BTreeMap;
use std::sync::Arc;

use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint;

use crate::capability::ProviderQuotaCapability;
use crate::provider::ProviderQuotaAdapter;
use crate::providers::{
    AntigravityProviderQuotaAdapter, CodexProviderQuotaAdapter, DefaultProviderQuotaAdapter,
    KiroProviderQuotaAdapter, XaiProviderQuotaAdapter, VERTEX_AI_PROVIDER_ADAPTER,
};

#[derive(Clone)]
pub struct ProviderQuotaService {
    adapters: BTreeMap<String, Arc<dyn ProviderQuotaAdapter>>,
    default_adapter: Arc<dyn ProviderQuotaAdapter>,
}

impl std::fmt::Debug for ProviderQuotaService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderQuotaService")
            .field("provider_types", &self.adapters.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Default for ProviderQuotaService {
    fn default() -> Self {
        Self {
            adapters: BTreeMap::new(),
            default_adapter: Arc::new(DefaultProviderQuotaAdapter),
        }
    }
}

impl ProviderQuotaService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_builtin_adapters() -> Self {
        Self::new()
            .with_adapter(Arc::new(AntigravityProviderQuotaAdapter))
            .with_adapter(Arc::new(CodexProviderQuotaAdapter))
            .with_adapter(Arc::new(KiroProviderQuotaAdapter))
            .with_adapter(Arc::new(XaiProviderQuotaAdapter))
            .with_adapter(Arc::new(VERTEX_AI_PROVIDER_ADAPTER))
    }

    pub fn with_adapter(mut self, adapter: Arc<dyn ProviderQuotaAdapter>) -> Self {
        self.adapters
            .insert(adapter.provider_type().trim().to_ascii_lowercase(), adapter);
        self
    }

    pub fn adapter(&self, provider_type: &str) -> Arc<dyn ProviderQuotaAdapter> {
        self.adapters
            .get(provider_type.trim().to_ascii_lowercase().as_str())
            .cloned()
            .unwrap_or_else(|| self.default_adapter.clone())
    }

    pub fn provider_types(&self) -> impl Iterator<Item = &str> {
        self.adapters.keys().map(String::as_str)
    }

    pub fn provider_types_for_capability(
        &self,
        capability: ProviderQuotaCapability,
    ) -> Vec<String> {
        self.adapters
            .iter()
            .filter(|(_, adapter)| adapter.capabilities().supports(capability))
            .map(|(provider_type, _)| provider_type.clone())
            .collect()
    }

    pub fn supports_quota_refresh(&self, provider_type: &str) -> bool {
        self.adapter(provider_type).supports_quota_refresh()
    }

    pub fn quota_refresh_endpoint_for_provider(
        &self,
        provider_type: &str,
        endpoints: &[StoredProviderCatalogEndpoint],
        include_inactive: bool,
    ) -> Option<StoredProviderCatalogEndpoint> {
        self.adapter(provider_type)
            .quota_refresh_endpoint(endpoints, include_inactive)
    }

    pub fn quota_refresh_unsupported_message(&self, provider_type: &str) -> String {
        self.adapter(provider_type)
            .quota_refresh_unsupported_message()
    }

    pub fn quota_refresh_missing_endpoint_message(&self, provider_type: &str) -> String {
        self.adapter(provider_type)
            .quota_refresh_missing_endpoint_message()
    }
}
