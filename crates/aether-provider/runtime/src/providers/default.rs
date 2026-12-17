use crate::provider::ProviderQuotaAdapter;

#[derive(Debug, Clone, Default)]
pub struct DefaultProviderQuotaAdapter;

impl ProviderQuotaAdapter for DefaultProviderQuotaAdapter {
    fn provider_type(&self) -> &'static str {
        "default"
    }
}
