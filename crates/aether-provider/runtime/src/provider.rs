use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
};
use serde_json::{Map, Value};

use crate::capability::{ProviderQuotaCapabilities, ProviderQuotaCapability};
use crate::plan::normalize_provider_plan_tier;
use crate::quota::provider_key_quota_exhausted;

#[derive(Debug, Clone)]
pub struct ProviderQuotaMemberInput<'a> {
    pub provider_type: &'a str,
    pub key: &'a StoredProviderCatalogKey,
    pub auth_config: Option<&'a Map<String, Value>>,
    /// The provider-side model selected for the current request.  Quota
    /// snapshots may contain several independent windows, so adapters use
    /// this value to select the applicable bucket instead of treating the
    /// whole account as one quota.
    pub provider_model_name: Option<&'a str>,
}

pub trait ProviderQuotaAdapter: Send + Sync {
    fn provider_type(&self) -> &'static str;

    fn capabilities(&self) -> ProviderQuotaCapabilities {
        ProviderQuotaCapabilities::default()
    }

    fn supports_quota_refresh(&self) -> bool {
        self.capabilities()
            .supports(ProviderQuotaCapability::QuotaRefresh)
    }

    fn quota_refresh_endpoint(
        &self,
        endpoints: &[StoredProviderCatalogEndpoint],
        include_inactive: bool,
    ) -> Option<StoredProviderCatalogEndpoint> {
        if !self.supports_quota_refresh() {
            return None;
        }
        provider_matching_endpoint(endpoints, include_inactive, |_| true)
    }

    fn quota_refresh_unsupported_message(&self) -> String {
        "该 Provider 暂不支持自动刷新额度".to_string()
    }

    fn quota_refresh_missing_endpoint_message(&self) -> String {
        "找不到有效端点".to_string()
    }

    fn normalize_plan_tier(&self, value: &str) -> Option<String> {
        normalize_provider_plan_tier(value, self.provider_type())
    }

    fn quota_exhausted(&self, input: &ProviderQuotaMemberInput<'_>) -> bool {
        provider_key_quota_exhausted(input.key, input.provider_type, input.provider_model_name)
    }

    fn quota_hard_blocked(&self, _input: &ProviderQuotaMemberInput<'_>) -> bool {
        false
    }
}

pub(crate) fn provider_matching_endpoint<F>(
    endpoints: &[StoredProviderCatalogEndpoint],
    include_inactive: bool,
    predicate: F,
) -> Option<StoredProviderCatalogEndpoint>
where
    F: Fn(&StoredProviderCatalogEndpoint) -> bool,
{
    endpoints
        .iter()
        .find(|endpoint| endpoint.is_active && predicate(endpoint))
        .cloned()
        .or_else(|| {
            include_inactive.then(|| {
                endpoints
                    .iter()
                    .find(|endpoint| !endpoint.is_active && predicate(endpoint))
                    .cloned()
            })?
        })
}

pub(crate) fn provider_endpoint_format_matches(
    endpoint: &StoredProviderCatalogEndpoint,
    expected: &str,
) -> bool {
    endpoint
        .api_format
        .trim()
        .eq_ignore_ascii_case(expected.trim())
}
