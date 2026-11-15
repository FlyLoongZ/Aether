use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::repository::billing::MAX_USAGE_POLICY_TOTAL_RULES;

const MAX_USAGE_POLICY_LEDGER_ID_BYTES: usize = 128;

/// Converts an injected epoch-second window boundary into the instant it names.
///
/// Window bounds stay `u64` because they are computed boundaries, not stored instants: a
/// caller does `admitted_at + window_secs`, or resolves a calendar edge to seconds.
/// Everything stored is a `DateTime<Utc>`, so a comparison converts the boundary once
/// instead of narrowing the instant back to whole seconds.
///
/// `i64::try_from` rather than `as i64`, so an out-of-range bound saturates to the end of
/// the representable range instead of wrapping `u64::MAX` into 1969. Bounds are whole
/// seconds and admissions are written from a whole-second clock reading, so the
/// conversion is exact.
fn instant_from_unix_secs(unix_secs: u64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(i64::try_from(unix_secs).unwrap_or(i64::MAX), 0)
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UsagePolicyRequestWindow {
    pub starts_at_unix_secs: u64,
    pub ends_at_unix_secs: u64,
    pub limit_requests: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReserveUsagePolicyRequestInput {
    pub request_id: String,
    pub subject_id: String,
    pub event_token: String,
    /// The instant this request was admitted. A stored instant (`timestamptz`), not a window
    /// boundary: it is read back, compared against other rows and rendered.
    pub admitted_at: DateTime<Utc>,
    /// Exclusive instant after which this admission cannot affect any supplied window and its
    /// idempotency tombstone may be deleted safely.
    pub retain_until: DateTime<Utc>,
    pub windows: Vec<UsagePolicyRequestWindow>,
}

impl ReserveUsagePolicyRequestInput {
    pub fn validate(&self) -> Result<(), crate::DataLayerError> {
        validate_bounded_id(&self.request_id, "usage policy request_id")?;
        validate_bounded_id(&self.subject_id, "usage policy subject_id")?;
        validate_bounded_id(&self.event_token, "usage policy event_token")?;
        // `admitted_at` / `retain_until` used to be validated with `validate_database_u64`
        // because a `u64` can hold a value the database integer range cannot. A
        // `DateTime<Utc>` cannot: chrono's range sits entirely inside `timestamptz`'s, and a
        // typed instant has no representation for a negative or overflowing epoch. The check
        // is therefore unreachable rather than removed.
        if self.windows.is_empty() || self.windows.len() > MAX_USAGE_POLICY_TOTAL_RULES {
            return Err(crate::DataLayerError::InvalidInput(format!(
                "usage policy request admission requires 1 to {MAX_USAGE_POLICY_TOTAL_RULES} windows"
            )));
        }
        for (index, window) in self.windows.iter().enumerate() {
            validate_database_u64(
                window.starts_at_unix_secs,
                &format!("usage policy request window {index} start"),
            )?;
            validate_database_u64(
                window.ends_at_unix_secs,
                &format!("usage policy request window {index} end"),
            )?;
            validate_database_u64(
                window.limit_requests,
                &format!("usage policy request window {index} limit"),
            )?;
            // `starts_at`/`ends_at` stay integers, so each side is compared as an instant:
            // the boundary is converted once, the stored instant is never narrowed.
            if window.limit_requests == 0
                || window.starts_at_unix_secs >= window.ends_at_unix_secs
                || self.admitted_at < instant_from_unix_secs(window.starts_at_unix_secs)
                || self.admitted_at >= instant_from_unix_secs(window.ends_at_unix_secs)
            {
                return Err(crate::DataLayerError::InvalidInput(format!(
                    "usage policy request window {index} does not contain admission or has invalid bounds"
                )));
            }
            if self.retain_until < instant_from_unix_secs(window.ends_at_unix_secs) {
                return Err(crate::DataLayerError::InvalidInput(format!(
                    "usage policy request retain_until precedes window {index} end"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsagePolicyRequestAdmissionState {
    Active,
    Released,
}

impl UsagePolicyRequestAdmissionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Released => "released",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "released" => Some(Self::Released),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ReserveUsagePolicyRequestOutcome {
    Allowed,
    Rejected {
        window_index: usize,
        limit_requests: u64,
        used_requests: u64,
    },
    AlreadyReleased,
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReleaseUsagePolicyRequestAdmissionInput {
    pub request_id: String,
    pub subject_id: String,
    pub event_token: String,
    /// The instant the admission is released.
    pub released_at: DateTime<Utc>,
}

impl ReleaseUsagePolicyRequestAdmissionInput {
    pub fn validate(&self) -> Result<(), crate::DataLayerError> {
        validate_bounded_id(&self.request_id, "usage policy request_id")?;
        validate_bounded_id(&self.subject_id, "usage policy subject_id")?;
        validate_bounded_id(&self.event_token, "usage policy event_token")?;
        // `released_at` needs no range check once it is an instant: see
        // `ReserveUsagePolicyRequestInput::validate` for why the `u64` bound was removed.
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredUsagePolicyRequestAdmission {
    pub request_id: String,
    pub subject_id: String,
    pub event_token: String,
    pub admitted_at: DateTime<Utc>,
    pub retain_until: DateTime<Utc>,
    pub state: UsagePolicyRequestAdmissionState,
    /// `None` exactly while `state` is `Active`.
    ///
    /// The column is `NULL` until the row is released, and the database enforces the pairing
    /// (`state = 'active'` implies `released_at IS NULL`). Absence must stay absence: filling
    /// in the epoch would turn "never released" into "released at 1970-01-01", which every
    /// "has this been released?" check would then answer wrongly.
    pub released_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UsagePolicyCostWindow {
    pub window_id: String,
    pub starts_at_unix_secs: u64,
    pub ends_at_unix_secs: u64,
    pub limit_cost_units: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReserveUsagePolicyCostInput {
    pub request_id: String,
    pub subject_id: String,
    pub reservation_token: String,
    pub admitted_at: DateTime<Utc>,
    pub reserved_cost_units: u64,
    pub reservation_expires_at: DateTime<Utc>,
    /// Exclusive instant after which this reservation can no longer affect any future window
    /// and its idempotency tombstone may be deleted safely.
    pub retain_until: DateTime<Utc>,
    pub windows: Vec<UsagePolicyCostWindow>,
}

impl ReserveUsagePolicyCostInput {
    pub fn validate(&self) -> Result<(), crate::DataLayerError> {
        validate_bounded_id(&self.request_id, "usage policy request_id")?;
        validate_bounded_id(&self.subject_id, "usage policy subject_id")?;
        validate_bounded_id(&self.reservation_token, "usage policy reservation_token")?;
        validate_cost_units(self.reserved_cost_units, "reserved_cost_units")?;
        if self.reservation_expires_at <= self.admitted_at {
            return Err(crate::DataLayerError::InvalidInput(
                "usage policy reservation must expire after admission".to_string(),
            ));
        }
        if self.retain_until < self.reservation_expires_at {
            return Err(crate::DataLayerError::InvalidInput(
                "usage policy retain_until must not precede reservation expiry".to_string(),
            ));
        }
        if self.windows.is_empty() || self.windows.len() > MAX_USAGE_POLICY_TOTAL_RULES {
            return Err(crate::DataLayerError::InvalidInput(format!(
                "usage policy reservation requires 1 to {MAX_USAGE_POLICY_TOTAL_RULES} windows"
            )));
        }
        for (index, window) in self.windows.iter().enumerate() {
            validate_non_empty_id(
                &window.window_id,
                &format!("usage policy window {index} id"),
            )?;
            validate_cost_units(
                window.limit_cost_units,
                &format!("usage policy window {index} limit_cost_units"),
            )?;
            // Same boundary rule as the request admission: the integer window edge is
            // converted to an instant, the stored instant is not narrowed.
            if window.limit_cost_units == 0
                || window.starts_at_unix_secs >= window.ends_at_unix_secs
                || self.admitted_at < instant_from_unix_secs(window.starts_at_unix_secs)
                || self.admitted_at >= instant_from_unix_secs(window.ends_at_unix_secs)
            {
                return Err(crate::DataLayerError::InvalidInput(format!(
                    "usage policy window {index} does not contain admission or has invalid bounds"
                )));
            }
            if self.windows[..index]
                .iter()
                .any(|previous| previous.window_id == window.window_id)
            {
                return Err(crate::DataLayerError::InvalidInput(format!(
                    "usage policy window {index} duplicates window_id {}",
                    window.window_id
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsagePolicyCostReservationState {
    Reserved,
    Finalized,
    Released,
}

impl UsagePolicyCostReservationState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reserved => "reserved",
            Self::Finalized => "finalized",
            Self::Released => "released",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "reserved" => Some(Self::Reserved),
            "finalized" => Some(Self::Finalized),
            "released" => Some(Self::Released),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ReserveUsagePolicyCostOutcome {
    Allowed {
        reserved_cost_units: u64,
        additional_reserved_cost_units: u64,
    },
    Rejected {
        window_index: usize,
        limit_cost_units: u64,
        used_cost_units: u64,
    },
    AlreadyTerminal {
        state: UsagePolicyCostReservationState,
    },
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReconcileUsagePolicyCostInput {
    pub request_id: String,
    pub subject_id: String,
    pub reservation_token: String,
    pub actual_cost_units: u64,
    pub terminal_state: UsagePolicyCostReservationState,
    pub finalized_at: DateTime<Utc>,
}

impl ReconcileUsagePolicyCostInput {
    pub fn validate(&self) -> Result<(), crate::DataLayerError> {
        validate_bounded_id(&self.request_id, "usage policy request_id")?;
        validate_bounded_id(&self.subject_id, "usage policy subject_id")?;
        validate_bounded_id(&self.reservation_token, "usage policy reservation_token")?;
        validate_cost_units(self.actual_cost_units, "actual_cost_units")?;
        match self.terminal_state {
            UsagePolicyCostReservationState::Reserved => Err(crate::DataLayerError::InvalidInput(
                "usage policy reconciliation requires a terminal state".to_string(),
            )),
            UsagePolicyCostReservationState::Released if self.actual_cost_units != 0 => {
                Err(crate::DataLayerError::InvalidInput(
                    "released usage policy reservations must have zero actual cost".to_string(),
                ))
            }
            UsagePolicyCostReservationState::Finalized
            | UsagePolicyCostReservationState::Released => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredUsagePolicyCostReservation {
    pub request_id: String,
    pub subject_id: String,
    pub reservation_token: String,
    pub admitted_at: DateTime<Utc>,
    pub reserved_cost_units: u64,
    pub actual_cost_units: Option<u64>,
    pub state: UsagePolicyCostReservationState,
    pub reservation_expires_at: DateTime<Utc>,
    pub retain_until: DateTime<Utc>,
    /// `None` exactly while `state` is `Reserved`, mirroring the `NULL` column: an
    /// unfinalized reservation must not read as "finalized at the epoch".
    pub finalized_at: Option<DateTime<Utc>>,
}

fn validate_non_empty_id(value: &str, field: &str) -> Result<(), crate::DataLayerError> {
    if value.trim().is_empty() {
        return Err(crate::DataLayerError::InvalidInput(format!(
            "{field} must not be empty"
        )));
    }
    Ok(())
}

fn validate_bounded_id(value: &str, field: &str) -> Result<(), crate::DataLayerError> {
    validate_non_empty_id(value, field)?;
    if value.len() > MAX_USAGE_POLICY_LEDGER_ID_BYTES {
        return Err(crate::DataLayerError::InvalidInput(format!(
            "{field} exceeds {MAX_USAGE_POLICY_LEDGER_ID_BYTES} bytes"
        )));
    }
    Ok(())
}

fn validate_database_u64(value: u64, field: &str) -> Result<(), crate::DataLayerError> {
    if value > i64::MAX as u64 {
        return Err(crate::DataLayerError::InvalidInput(format!(
            "{field} exceeds the database integer range"
        )));
    }
    Ok(())
}

fn validate_cost_units(value: u64, field: &str) -> Result<(), crate::DataLayerError> {
    if value > i64::MAX as u64 {
        return Err(crate::DataLayerError::InvalidInput(format!(
            "{field} exceeds the database integer range"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UsageSettlementInput {
    pub request_id: String,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    #[serde(default)]
    pub api_key_is_standalone: bool,
    pub provider_id: Option<String>,
    pub status: String,
    pub billing_status: String,
    pub total_cost_usd: f64,
    pub actual_total_cost_usd: f64,
    /// Customer charge after all captured billing factors, independent of upstream cost.
    /// Missing values retain the legacy charge based on `actual_total_cost_usd`.
    #[serde(default)]
    pub billing_cost_usd: Option<f64>,
    /// The instant settlement was finalized; `None` lets the adapter stamp "now".
    pub finalized_at: Option<DateTime<Utc>>,
}

impl UsageSettlementInput {
    pub fn validate(&self) -> Result<(), crate::DataLayerError> {
        if self.request_id.trim().is_empty() {
            return Err(crate::DataLayerError::InvalidInput(
                "settlement request_id cannot be empty".to_string(),
            ));
        }
        if self.status.trim().is_empty() || self.billing_status.trim().is_empty() {
            return Err(crate::DataLayerError::InvalidInput(
                "settlement status cannot be empty".to_string(),
            ));
        }
        if !self.total_cost_usd.is_finite() || !self.actual_total_cost_usd.is_finite() {
            return Err(crate::DataLayerError::InvalidInput(
                "settlement cost must be finite".to_string(),
            ));
        }
        if self
            .billing_cost_usd
            .is_some_and(|value| !value.is_finite() || value < 0.0)
        {
            return Err(crate::DataLayerError::InvalidInput(
                "settlement billing_cost_usd must be finite and non-negative".to_string(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StoredUsageSettlement {
    pub request_id: String,
    pub wallet_id: Option<String>,
    pub billing_status: String,
    pub wallet_balance_before: Option<f64>,
    pub wallet_balance_after: Option<f64>,
    pub wallet_recharge_balance_before: Option<f64>,
    pub wallet_recharge_balance_after: Option<f64>,
    pub wallet_gift_balance_before: Option<f64>,
    pub wallet_gift_balance_after: Option<f64>,
    pub provider_monthly_used_usd: Option<f64>,
    /// `None` when the settlement snapshot has never been finalized; the column is nullable
    /// and an unsnapshotted settlement must not claim a 1970 finalization.
    pub finalized_at: Option<DateTime<Utc>>,
}

#[async_trait]
pub trait SettlementWriteRepository: Send + Sync {
    async fn reserve_usage_policy_request(
        &self,
        input: ReserveUsagePolicyRequestInput,
    ) -> Result<ReserveUsagePolicyRequestOutcome, crate::DataLayerError>;

    async fn release_usage_policy_request_admission(
        &self,
        input: ReleaseUsagePolicyRequestAdmissionInput,
    ) -> Result<Option<StoredUsagePolicyRequestAdmission>, crate::DataLayerError>;

    async fn cleanup_usage_policy_request_admissions(
        &self,
        now_unix_secs: u64,
        batch_size: usize,
    ) -> Result<usize, crate::DataLayerError> {
        let _ = (now_unix_secs, batch_size);
        Ok(0)
    }

    async fn reserve_usage_policy_cost(
        &self,
        input: ReserveUsagePolicyCostInput,
    ) -> Result<ReserveUsagePolicyCostOutcome, crate::DataLayerError>;

    async fn reconcile_usage_policy_cost(
        &self,
        input: ReconcileUsagePolicyCostInput,
    ) -> Result<Option<StoredUsagePolicyCostReservation>, crate::DataLayerError>;

    async fn cleanup_usage_policy_cost_reservations(
        &self,
        now_unix_secs: u64,
        batch_size: usize,
    ) -> Result<usize, crate::DataLayerError> {
        let _ = (now_unix_secs, batch_size);
        Ok(0)
    }

    async fn settle_usage(
        &self,
        input: UsageSettlementInput,
    ) -> Result<Option<StoredUsageSettlement>, crate::DataLayerError>;
}

pub trait SettlementRepository: SettlementWriteRepository + Send + Sync {}

impl<T> SettlementRepository for T where T: SettlementWriteRepository + Send + Sync {}

pub const SETTLEMENT_EPSILON_USD: f64 = 0.000_000_01;

#[derive(Debug, Clone, Copy)]
pub struct WalletDebitPlan {
    pub recharge_deduction: f64,
    pub gift_deduction: f64,
    pub recharge_overdraft: f64,
}

impl WalletDebitPlan {
    pub fn after_balances(self, recharge_balance: f64, gift_balance: f64) -> (f64, f64) {
        (
            recharge_balance - self.recharge_deduction - self.recharge_overdraft,
            gift_balance - self.gift_deduction,
        )
    }
}

pub fn finite_wallet_available_usd(recharge_balance: f64, gift_balance: f64) -> f64 {
    recharge_balance.max(0.0) + gift_balance.max(0.0)
}

/// Reject corrupted or overflowing financial values before usage settlement mutates a wallet.
/// Recharge balances may legitimately be negative after an admitted request settles, but gift
/// balances and cumulative consumption may not be negative. Derived totals must remain finite so
/// persisted `NaN`/infinity values cannot turn a finite wallet into an implicit unlimited wallet.
pub fn validate_wallet_settlement_values(
    recharge_balance: f64,
    gift_balance: f64,
    total_consumed: f64,
    additional_consumed: f64,
) -> Result<(), crate::DataLayerError> {
    let balance_total = recharge_balance + gift_balance;
    let consumed_after = total_consumed + additional_consumed;
    if !recharge_balance.is_finite()
        || !gift_balance.is_finite()
        || gift_balance < 0.0
        || !balance_total.is_finite()
        || !total_consumed.is_finite()
        || total_consumed < 0.0
        || !additional_consumed.is_finite()
        || additional_consumed < 0.0
        || !consumed_after.is_finite()
    {
        return Err(crate::DataLayerError::UnexpectedValue(
            "wallet financial state is invalid for usage settlement".to_string(),
        ));
    }
    Ok(())
}

pub fn plan_finite_wallet_debit(
    recharge_balance: f64,
    gift_balance: f64,
    requested_usd: f64,
) -> WalletDebitPlan {
    let requested_usd = requested_usd.max(0.0);
    let recharge_deduction = recharge_balance.max(0.0).min(requested_usd);
    let after_recharge_remaining = (requested_usd - recharge_deduction).max(0.0);
    let gift_deduction = gift_balance.max(0.0).min(after_recharge_remaining);
    let recharge_overdraft = (after_recharge_remaining - gift_deduction).max(0.0);
    WalletDebitPlan {
        recharge_deduction,
        gift_deduction,
        recharge_overdraft,
    }
}

pub fn settlement_billing_status_for_usage_status(status: &str) -> &'static str {
    match status {
        "completed" | "cancelled" => "settled",
        _ => "void",
    }
}

pub fn settlement_billable_cost_usd(input: &UsageSettlementInput) -> f64 {
    input
        .billing_cost_usd
        .unwrap_or(input.actual_total_cost_usd)
        .max(0.0)
}

#[cfg(test)]
mod tests {
    use super::{
        settlement_billable_cost_usd, validate_wallet_settlement_values,
        ReconcileUsagePolicyCostInput, ReserveUsagePolicyCostInput, ReserveUsagePolicyRequestInput,
        UsagePolicyCostReservationState, UsagePolicyCostWindow, UsagePolicyRequestWindow,
        UsageSettlementInput,
    };

    /// Fixtures spell instants as epoch seconds because that is how they read as data; the
    /// fields they build hold real instants.
    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
            .expect("test timestamp should be in range")
    }

    #[test]
    fn rejects_invalid_settlement_input() {
        let input = UsageSettlementInput {
            request_id: "".to_string(),
            user_id: None,
            api_key_id: None,
            api_key_is_standalone: false,
            provider_id: None,
            status: "completed".to_string(),
            billing_status: "pending".to_string(),
            total_cost_usd: 0.1,
            actual_total_cost_usd: 0.1,
            billing_cost_usd: None,
            finalized_at: None,
        };
        assert!(input.validate().is_err());
    }

    #[test]
    fn explicit_customer_charge_is_validated_independently_of_upstream_cost() {
        let mut input: UsageSettlementInput = serde_json::from_value(serde_json::json!({
            "request_id": "billing-charge",
            "user_id": "user-1",
            "api_key_id": null,
            "provider_id": "provider-1",
            "status": "completed",
            "billing_status": "pending",
            "total_cost_usd": 2.0,
            "actual_total_cost_usd": 0.5,
            "finalized_at": null,
        }))
        .expect("legacy settlement input should deserialize");
        assert_eq!(input.billing_cost_usd, None);
        assert_eq!(settlement_billable_cost_usd(&input), 0.5);
        assert!(input.validate().is_ok());

        for charge in [3.0, 0.0] {
            input.billing_cost_usd = Some(charge);
            assert!(input.validate().is_ok());
            assert_eq!(settlement_billable_cost_usd(&input), charge);
            assert_eq!(input.actual_total_cost_usd, 0.5);
            assert_eq!(
                serde_json::from_value::<UsageSettlementInput>(
                    serde_json::to_value(&input).unwrap()
                )
                .unwrap(),
                input
            );
        }

        for charge in [-0.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            input.billing_cost_usd = Some(charge);
            assert!(input.validate().is_err());
        }
    }

    #[test]
    fn wallet_settlement_values_reject_corruption_and_overflow() {
        assert!(validate_wallet_settlement_values(-3.0, 0.0, 12.0, 1.0).is_ok());
        for (recharge, gift, consumed, additional) in [
            (f64::NAN, 0.0, 0.0, 1.0),
            (f64::INFINITY, 0.0, 0.0, 1.0),
            (0.0, f64::NAN, 0.0, 1.0),
            (0.0, -0.01, 0.0, 1.0),
            (0.0, 0.0, f64::INFINITY, 1.0),
            (0.0, 0.0, -0.01, 1.0),
            (0.0, 0.0, 0.0, f64::NAN),
            (f64::MAX, f64::MAX, 0.0, 1.0),
            (0.0, 0.0, f64::MAX, f64::MAX),
        ] {
            assert!(
                validate_wallet_settlement_values(recharge, gift, consumed, additional).is_err()
            );
        }
    }

    #[test]
    fn validates_request_admission_window_and_retention_bounds() {
        let valid = ReserveUsagePolicyRequestInput {
            request_id: "request-1".to_string(),
            subject_id: "user-1".to_string(),
            event_token: "event-1".to_string(),
            admitted_at: ts(100),
            retain_until: ts(200),
            windows: vec![UsagePolicyRequestWindow {
                starts_at_unix_secs: 50,
                ends_at_unix_secs: 200,
                limit_requests: 10,
            }],
        };
        assert!(valid.validate().is_ok());

        let mut invalid_retention = valid.clone();
        invalid_retention.retain_until = ts(199);
        assert!(invalid_retention.validate().is_err());

        let mut invalid_window = valid;
        invalid_window.windows[0].starts_at_unix_secs = 101;
        assert!(invalid_window.validate().is_err());
    }

    #[test]
    fn usage_policy_cost_ids_match_sql_column_bounds() {
        let bounded = "x".repeat(128);
        let reserve = ReserveUsagePolicyCostInput {
            request_id: bounded.clone(),
            subject_id: bounded.clone(),
            reservation_token: bounded.clone(),
            admitted_at: ts(100),
            reserved_cost_units: 1,
            reservation_expires_at: ts(150),
            retain_until: ts(200),
            windows: vec![UsagePolicyCostWindow {
                window_id: "window-1".to_string(),
                starts_at_unix_secs: 50,
                ends_at_unix_secs: 200,
                limit_cost_units: 10,
            }],
        };
        assert!(reserve.validate().is_ok());

        for field in ["request_id", "subject_id", "reservation_token"] {
            let mut too_long = reserve.clone();
            match field {
                "request_id" => too_long.request_id.push('x'),
                "subject_id" => too_long.subject_id.push('x'),
                "reservation_token" => too_long.reservation_token.push('x'),
                _ => unreachable!(),
            }
            assert!(too_long.validate().is_err(), "{field} must be bounded");
        }

        let reconcile = ReconcileUsagePolicyCostInput {
            request_id: bounded.clone(),
            subject_id: bounded.clone(),
            reservation_token: bounded,
            actual_cost_units: 1,
            terminal_state: UsagePolicyCostReservationState::Finalized,
            finalized_at: ts(200),
        };
        assert!(reconcile.validate().is_ok());
        for field in ["request_id", "subject_id", "reservation_token"] {
            let mut too_long = reconcile.clone();
            match field {
                "request_id" => too_long.request_id.push('x'),
                "subject_id" => too_long.subject_id.push('x'),
                "reservation_token" => too_long.reservation_token.push('x'),
                _ => unreachable!(),
            }
            assert!(too_long.validate().is_err(), "{field} must be bounded");
        }
    }
}
