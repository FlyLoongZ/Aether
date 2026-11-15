use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::quantize_money;

const SECONDS_PER_DAY: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderBillingType {
    MonthlyQuota,
    PayAsYouGo,
    FreeTier,
    Unknown,
}

impl ProviderBillingType {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "monthly_quota" => Self::MonthlyQuota,
            "pay_as_you_go" => Self::PayAsYouGo,
            "free_tier" => Self::FreeTier,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderQuotaSnapshot {
    pub provider_id: String,
    pub billing_type: ProviderBillingType,
    pub monthly_quota_usd: Option<f64>,
    pub monthly_used_usd: f64,
    pub quota_reset_day: Option<u64>,
    pub quota_last_reset_at: Option<DateTime<Utc>>,
    pub quota_expires_at: Option<DateTime<Utc>>,
    pub is_active: bool,
}

/// The injected `now` arrives in epoch seconds (it is a clock value, not a stored
/// instant). Negative values cannot come from the repository layer, but clamp rather
/// than wrap so a hand-built snapshot cannot read as the far future.
fn instant_from_unix_secs(secs: u64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(i64::try_from(secs).unwrap_or(i64::MAX), 0)
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

impl ProviderQuotaSnapshot {
    pub fn remaining_quota_usd(&self) -> Option<f64> {
        self.monthly_quota_usd
            .map(|quota| quantize_money(quota - self.monthly_used_usd))
    }

    /// `now_unix_secs` is an injected clock value, not a stored instant, so it stays
    /// in seconds; the comparison itself happens between instants.
    pub fn is_expired(&self, now_unix_secs: u64) -> bool {
        let now = instant_from_unix_secs(now_unix_secs);
        self.quota_expires_at
            .is_some_and(|expires_at| expires_at <= now)
    }

    /// Same injected-clock contract as [`Self::is_expired`].
    pub fn should_reset(&self, now_unix_secs: u64) -> bool {
        if self.billing_type != ProviderBillingType::MonthlyQuota || !self.is_active {
            return false;
        }
        let Some(reset_day) = self.quota_reset_day.filter(|value| *value > 0) else {
            return false;
        };
        let Some(last_reset) = self.quota_last_reset_at else {
            return true;
        };
        let now = instant_from_unix_secs(now_unix_secs);
        let period = chrono::Duration::seconds(
            i64::try_from(reset_day.saturating_mul(SECONDS_PER_DAY)).unwrap_or(i64::MAX),
        );
        now.signed_duration_since(last_reset) >= period
    }
}

#[cfg(test)]
mod tests {
    use super::{instant_from_unix_secs, ProviderBillingType, ProviderQuotaSnapshot};

    #[test]
    fn monthly_quota_resets_after_period() {
        let snapshot = ProviderQuotaSnapshot {
            provider_id: "provider-1".to_string(),
            billing_type: ProviderBillingType::MonthlyQuota,
            monthly_quota_usd: Some(20.0),
            monthly_used_usd: 5.0,
            quota_reset_day: Some(7),
            quota_last_reset_at: Some(instant_from_unix_secs(1_000)),
            quota_expires_at: None,
            is_active: true,
        };

        assert!(!snapshot.should_reset(1_000 + 6 * 24 * 60 * 60));
        assert!(snapshot.should_reset(1_000 + 7 * 24 * 60 * 60));
        assert_eq!(snapshot.remaining_quota_usd(), Some(15.0));
    }
}
