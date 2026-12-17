#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderQuotaCapability {
    PlanTier,
    QuotaReset,
    QuotaRefresh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProviderQuotaCapabilities {
    pub plan_tier: bool,
    pub quota_reset: bool,
    pub quota_refresh: bool,
}

impl ProviderQuotaCapabilities {
    pub fn supports(self, capability: ProviderQuotaCapability) -> bool {
        match capability {
            ProviderQuotaCapability::PlanTier => self.plan_tier,
            ProviderQuotaCapability::QuotaReset => self.quota_reset,
            ProviderQuotaCapability::QuotaRefresh => self.quota_refresh,
        }
    }
}
