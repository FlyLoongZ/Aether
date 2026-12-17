use crate::provider::ProviderQuotaAdapter;

#[derive(Debug, Clone, Copy)]
pub struct UnsupportedQuotaProviderQuotaAdapter {
    provider_type: &'static str,
    quota_refresh_unsupported_message: &'static str,
}

impl UnsupportedQuotaProviderQuotaAdapter {
    pub const fn new(
        provider_type: &'static str,
        quota_refresh_unsupported_message: &'static str,
    ) -> Self {
        Self {
            provider_type,
            quota_refresh_unsupported_message,
        }
    }
}

impl ProviderQuotaAdapter for UnsupportedQuotaProviderQuotaAdapter {
    fn provider_type(&self) -> &'static str {
        self.provider_type
    }

    fn quota_refresh_unsupported_message(&self) -> String {
        self.quota_refresh_unsupported_message.to_string()
    }
}

pub const VERTEX_AI_PROVIDER_ADAPTER: UnsupportedQuotaProviderQuotaAdapter =
    UnsupportedQuotaProviderQuotaAdapter::new(
        "vertex_ai",
        "Vertex AI 暂不支持自动刷新额度：额度属于 Google Cloud 项目/区域配额",
    );
