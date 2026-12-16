use aether_contracts::cache_weight::{value_weight, CacheWeight};
use async_trait::async_trait;
use chrono::{DateTime, Utc};

const WALLET_REDACTED_DEBUG_VALUE: &str = "[REDACTED]";

fn wallet_redacted_debug_option<T>(value: &Option<T>) -> Option<&'static str> {
    value.as_ref().map(|_| WALLET_REDACTED_DEBUG_VALUE)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]

pub enum WalletLookupKey<'a> {
    WalletId(&'a str),
    UserId(&'a str),
    ApiKeyId(&'a str),
}

const STRIPE_CLIENT_SECRET_ENCRYPTED_KEY: &str = "_stripe_client_secret_encrypted";
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct StoredWalletSnapshot {
    pub id: String,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub balance: f64,
    pub gift_balance: f64,
    pub limit_mode: String,
    pub currency: String,
    pub status: String,
    pub total_recharged: f64,
    pub total_consumed: f64,
    pub total_refunded: f64,
    pub total_adjusted: f64,
    pub updated_at: DateTime<Utc>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

/// Result of an idempotent authentication-wallet initialization.
///
/// Callers that may need to compensate a partially completed operation must
/// know whether the returned row was created by that operation or was already
/// present.  Returning this bit from the same atomic repository operation
/// avoids the racy `find -> initialize` ownership inference used previously.
pub struct InitializeAuthWalletOutcome {
    pub wallet: StoredWalletSnapshot,
    pub created: bool,
}

impl CacheWeight for StoredWalletSnapshot {
    fn cache_weight(&self) -> usize {
        value_weight::<Self>(
            self.id.capacity()
                + self.user_id.as_ref().map_or(0, String::capacity)
                + self.api_key_id.as_ref().map_or(0, String::capacity)
                + self.limit_mode.capacity()
                + self.currency.capacity()
                + self.status.capacity(),
        )
    }
}

impl StoredWalletSnapshot {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        user_id: Option<String>,
        api_key_id: Option<String>,
        balance: f64,
        gift_balance: f64,
        limit_mode: String,
        currency: String,
        status: String,
        total_recharged: f64,
        total_consumed: f64,
        total_refunded: f64,
        total_adjusted: f64,
        updated_at: DateTime<Utc>,
    ) -> Result<Self, crate::DataLayerError> {
        if id.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "wallet.id is empty".to_string(),
            ));
        }
        if limit_mode.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "wallet.limit_mode is empty".to_string(),
            ));
        }
        if currency.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "wallet.currency is empty".to_string(),
            ));
        }
        if status.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "wallet.status is empty".to_string(),
            ));
        }
        if !balance.is_finite()
            || !gift_balance.is_finite()
            || !total_recharged.is_finite()
            || !total_consumed.is_finite()
            || !total_refunded.is_finite()
            || !total_adjusted.is_finite()
        {
            return Err(crate::DataLayerError::UnexpectedValue(
                "wallet numeric value is not finite".to_string(),
            ));
        }
        Ok(Self {
            id,
            user_id,
            api_key_id,
            balance,
            gift_balance,
            limit_mode,
            currency,
            status,
            total_recharged,
            total_consumed,
            total_refunded,
            total_adjusted,
            updated_at,
        })
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]

pub struct AdminWalletListQuery {
    pub user_id: Option<String>,
    pub status: Option<String>,
    pub owner_type: Option<String>,
    pub limit: usize,
    pub offset: usize,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminWalletListItem {
    pub id: String,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub balance: f64,
    pub gift_balance: f64,
    pub limit_mode: String,
    pub currency: String,
    pub status: String,
    pub total_recharged: f64,
    pub total_consumed: f64,
    pub total_refunded: f64,
    pub total_adjusted: f64,
    pub user_name: Option<String>,
    pub api_key_name: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminWalletListPage {
    pub items: Vec<StoredAdminWalletListItem>,
    pub total: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]

pub struct AdminWalletLedgerQuery {
    pub category: Option<String>,
    pub reason_code: Option<String>,
    pub owner_type: Option<String>,
    pub limit: usize,
    pub offset: usize,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminWalletLedgerItem {
    pub id: String,
    pub wallet_id: String,
    pub category: String,
    pub reason_code: String,
    pub amount: f64,
    pub balance_before: f64,
    pub balance_after: f64,
    pub recharge_balance_before: f64,
    pub recharge_balance_after: f64,
    pub gift_balance_before: f64,
    pub gift_balance_after: f64,
    pub link_type: Option<String>,
    pub link_id: Option<String>,
    pub operator_id: Option<String>,
    pub operator_name: Option<String>,
    pub operator_email: Option<String>,
    pub description: Option<String>,
    pub wallet_user_id: Option<String>,
    pub wallet_user_name: Option<String>,
    pub wallet_api_key_id: Option<String>,
    pub api_key_name: Option<String>,
    pub wallet_status: String,
    pub created_at: Option<DateTime<Utc>>,
}
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminWalletLedgerPage {
    pub items: Vec<StoredAdminWalletLedgerItem>,
    pub total: u64,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminWalletTransaction {
    pub id: String,
    pub wallet_id: String,
    pub category: String,
    pub reason_code: String,
    pub amount: f64,
    pub balance_before: f64,
    pub balance_after: f64,
    pub recharge_balance_before: f64,
    pub recharge_balance_after: f64,
    pub gift_balance_before: f64,
    pub gift_balance_after: f64,
    pub link_type: Option<String>,
    pub link_id: Option<String>,
    pub operator_id: Option<String>,
    pub operator_name: Option<String>,
    pub operator_email: Option<String>,
    pub description: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct AdminWalletTransactionRecord {
    pub id: String,
    pub wallet_id: String,
    pub category: String,
    pub reason_code: String,
    pub amount: f64,
    pub balance_before: f64,
    pub balance_after: f64,
    pub recharge_balance_before: f64,
    pub recharge_balance_after: f64,
    pub gift_balance_before: f64,
    pub gift_balance_after: f64,
    pub link_type: Option<String>,
    pub link_id: Option<String>,
    pub operator_id: Option<String>,
    pub description: Option<String>,
    pub created_at: DateTime<Utc>,
}
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminWalletTransactionPage {
    pub items: Vec<StoredAdminWalletTransaction>,
    pub total: u64,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct StoredWalletDailyUsageLedger {
    pub id: Option<String>,
    pub billing_date: String,
    pub billing_timezone: String,
    pub total_cost_usd: f64,
    pub total_requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_creation_tokens: u64,
    pub cache_read_tokens: u64,
    pub first_finalized_at: Option<DateTime<Utc>>,
    pub last_finalized_at: Option<DateTime<Utc>>,
    pub aggregated_at: Option<DateTime<Utc>>,
}
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]

pub struct StoredWalletDailyUsageLedgerPage {
    pub items: Vec<StoredWalletDailyUsageLedger>,
    pub total: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]

pub struct AdminPaymentOrderListQuery {
    pub status: Option<String>,
    pub payment_method: Option<String>,
    pub limit: usize,
    pub offset: usize,
}
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminPaymentOrder {
    pub id: String,
    pub order_no: String,
    pub wallet_id: String,
    pub user_id: Option<String>,
    pub amount_usd: f64,
    pub pay_amount: Option<f64>,
    pub pay_currency: Option<String>,
    pub exchange_rate: Option<f64>,
    pub refunded_amount_usd: f64,
    pub refundable_amount_usd: f64,
    pub payment_method: String,
    #[serde(default)]
    pub payment_provider: Option<String>,
    #[serde(default)]
    pub order_kind: String,
    pub gateway_order_id: Option<String>,
    pub gateway_response: Option<serde_json::Value>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
    pub credited_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
}

impl std::fmt::Debug for StoredAdminPaymentOrder {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredAdminPaymentOrder")
            .field("id", &self.id)
            .field("order_no", &self.order_no)
            .field("wallet_id", &self.wallet_id)
            .field("user_id", &self.user_id)
            .field("amount_usd", &self.amount_usd)
            .field("payment_method", &self.payment_method)
            .field("payment_provider", &self.payment_provider)
            .field("order_kind", &self.order_kind)
            .field("gateway_order_id", &self.gateway_order_id)
            .field(
                "gateway_response",
                &wallet_redacted_debug_option(&self.gateway_response),
            )
            .field("status", &self.status)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct AdminWalletPaymentOrderRecord {
    pub id: String,
    pub order_no: String,
    pub wallet_id: String,
    pub user_id: Option<String>,
    pub amount_usd: f64,
    pub pay_amount: Option<f64>,
    pub pay_currency: Option<String>,
    pub exchange_rate: Option<f64>,
    pub refunded_amount_usd: f64,
    pub refundable_amount_usd: f64,
    pub payment_method: String,
    pub gateway_order_id: Option<String>,
    pub status: String,
    pub gateway_response: Option<serde_json::Value>,
    pub created_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
    pub credited_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
}

impl std::fmt::Debug for AdminWalletPaymentOrderRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AdminWalletPaymentOrderRecord")
            .field("id", &self.id)
            .field("order_no", &self.order_no)
            .field("wallet_id", &self.wallet_id)
            .field("user_id", &self.user_id)
            .field("amount_usd", &self.amount_usd)
            .field("payment_method", &self.payment_method)
            .field("gateway_order_id", &self.gateway_order_id)
            .field("status", &self.status)
            .field(
                "gateway_response",
                &wallet_redacted_debug_option(&self.gateway_response),
            )
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminPaymentOrderPage {
    pub items: Vec<StoredAdminPaymentOrder>,
    pub total: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]

pub struct AdminRedeemCodeBatchListQuery {
    pub status: Option<String>,
    pub limit: usize,
    pub offset: usize,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminRedeemCodeBatch {
    pub id: String,
    pub name: String,
    pub amount_usd: f64,
    pub currency: String,
    pub balance_bucket: String,
    pub total_count: u64,
    pub redeemed_count: u64,
    pub active_count: u64,
    pub status: String,
    pub description: Option<String>,
    pub created_by: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminRedeemCodeBatchPage {
    pub items: Vec<StoredAdminRedeemCodeBatch>,
    pub total: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]

pub struct AdminRedeemCodeListQuery {
    pub batch_id: String,
    pub status: Option<String>,
    pub limit: usize,
    pub offset: usize,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminRedeemCode {
    pub id: String,
    pub batch_id: String,
    pub batch_name: Option<String>,
    pub code_prefix: String,
    pub code_suffix: String,
    pub masked_code: String,
    pub status: String,
    pub redeemed_by_user_id: Option<String>,
    pub redeemed_by_user_name: Option<String>,
    pub redeemed_wallet_id: Option<String>,
    pub redeemed_payment_order_id: Option<String>,
    pub redeemed_order_no: Option<String>,
    pub redeemed_at: Option<DateTime<Utc>>,
    pub disabled_by: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminRedeemCodePage {
    pub items: Vec<StoredAdminRedeemCode>,
    pub total: u64,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct CreatedAdminRedeemCodePlaintext {
    pub code_id: String,
    pub code: String,
    pub masked_code: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct CreateAdminRedeemCodeBatchInput {
    pub name: String,
    pub amount_usd: f64,
    pub currency: String,
    pub balance_bucket: String,
    pub total_count: usize,
    pub expires_at: Option<DateTime<Utc>>,
    pub description: Option<String>,
    pub created_by: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct CreateAdminRedeemCodeBatchResult {
    pub batch: StoredAdminRedeemCodeBatch,
    pub codes: Vec<CreatedAdminRedeemCodePlaintext>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct DisableAdminRedeemCodeBatchInput {
    pub batch_id: String,
    pub operator_id: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct DeleteAdminRedeemCodeBatchInput {
    pub batch_id: String,
    pub operator_id: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct DisableAdminRedeemCodeInput {
    pub code_id: String,
    pub operator_id: Option<String>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct RedeemWalletCodeInput {
    pub code: String,
    pub user_id: String,
    pub order_no: String,
}

pub fn redeem_code_credits_recharge_balance(balance_bucket: &str) -> bool {
    balance_bucket.trim().eq_ignore_ascii_case("recharge")
}

pub fn redeem_code_payment_method(balance_bucket: &str) -> &'static str {
    if redeem_code_credits_recharge_balance(balance_bucket) {
        "card_code"
    } else {
        "gift_code"
    }
}

/// Canonicalize the payment-method namespace before it reaches storage.
///
/// Payment methods are identifiers, not display labels. Keeping one lowercase
/// representation prevents case-only aliases from bypassing payment-order
/// uniqueness rules across database backends.
pub fn canonicalize_payment_method(payment_method: &str) -> Result<String, String> {
    let normalized = payment_method.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return Err("payment method is required".to_string());
    }
    if normalized.chars().count() > 64 {
        return Err("payment method exceeds 64 characters".to_string());
    }
    if !normalized
        .chars()
        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-')
    {
        return Err("payment method contains invalid characters".to_string());
    }
    Ok(normalized)
}

/// Validate the relationship between a stored payment method, provider, and
/// channel.  Provider integrations use an explicit namespace so an order
/// cannot be attributed to a different provider than the one that created it.
/// order.  EPay is the one compatibility exception: older orders stored the
/// selected `alipay`/`wxpay` channel as the method while using `epay` as the
/// provider.
pub fn validate_payment_provider_channel_binding(
    payment_method: &str,
    payment_provider: Option<&str>,
    payment_channel: Option<&str>,
) -> Result<(), String> {
    let payment_method = canonicalize_payment_method(payment_method)?;
    let payment_provider = payment_provider
        .map(canonicalize_payment_method)
        .transpose()?;
    let payment_channel = payment_channel
        .map(canonicalize_payment_method)
        .transpose()?;

    let Some(payment_provider) = payment_provider else {
        return Ok(());
    };
    let Some(payment_channel) = payment_channel else {
        return Err("payment provider requires a payment channel".to_string());
    };

    let valid = match payment_provider.as_str() {
        "epay" => {
            matches!(payment_method.as_str(), "epay" | "alipay" | "wxpay")
                && (payment_method == "epay" || payment_channel == payment_method)
        }
        "alipay" => payment_method == "alipay" && payment_channel == "alipay",
        // Keep this list aligned with the repository's channel validation.
        // Accepting an arbitrary value here would let a repository caller
        // persist a channel that no provider integration can produce.
        "wxpay" => {
            payment_method == "wxpay"
                && matches!(payment_channel.as_str(), "native" | "h5" | "jsapi")
        }
        "stripe" => {
            payment_method == "stripe"
                && matches!(
                    payment_channel.as_str(),
                    "card" | "alipay" | "wechat_pay" | "link"
                )
        }
        "admin" => payment_method == "admin_grant" && payment_channel == "manual",
        _ => payment_method == payment_provider,
    };
    if valid {
        Ok(())
    } else {
        Err("payment method, provider, and channel binding mismatch".to_string())
    }
}

/// Validate the wallet-credit entries embedded in a plan entitlement snapshot.
///
/// A malformed `wallet_credit` must fail the whole fulfillment transaction.
/// Silently filtering it out would leave the entitlement active while the
/// balance promised by the plan was never delivered.  Entries for other
/// entitlement kinds are intentionally left to their existing validators.
pub fn validate_plan_wallet_credit_entitlements(
    entitlements: &serde_json::Value,
) -> Result<(), String> {
    let Some(items) = entitlements.as_array() else {
        return Err("plan entitlements must be an array".to_string());
    };
    for (index, item) in items.iter().enumerate() {
        let Some(object) = item.as_object() else {
            return Err(format!(
                "plan entitlement at index {index} must be an object"
            ));
        };
        let Some(kind) = object.get("type").and_then(serde_json::Value::as_str) else {
            return Err(format!("plan entitlement at index {index} is missing type"));
        };
        if !kind.eq_ignore_ascii_case("wallet_credit") {
            continue;
        }
        let Some(amount) = object.get("amount_usd").and_then(serde_json::Value::as_f64) else {
            return Err(format!(
                "wallet_credit.amount_usd is missing at entitlement index {index}"
            ));
        };
        if !amount.is_finite() || amount <= 0.0 {
            return Err(format!(
                "wallet_credit.amount_usd is invalid at entitlement index {index}"
            ));
        }
        if let Some(bucket) = object.get("balance_bucket") {
            let Some(bucket) = bucket.as_str() else {
                return Err(format!(
                    "wallet_credit.balance_bucket is invalid at entitlement index {index}"
                ));
            };
            if !matches!(
                bucket.trim().to_ascii_lowercase().as_str(),
                "recharge" | "gift"
            ) {
                return Err(format!(
                    "wallet_credit.balance_bucket is invalid at entitlement index {index}"
                ));
            }
        }
    }
    Ok(())
}

/// Validate the immutable fields of a plan-purchase order before any wallet
/// row or payment order is created.
///
/// The public handlers already perform most of these checks, but repository
/// methods are also called by administrative workflows and import/recovery
/// code. Keeping the checks here prevents a backend-specific caller from
/// persisting values that another adapter cannot represent (or that later
/// fulfillment would interpret differently).
pub fn validate_plan_purchase_order_input(
    input: &CreatePlanPurchaseOrderInput,
) -> Result<(), String> {
    fn required_identifier(value: &str, field: &str, max_len: usize) -> Result<(), String> {
        let value = value.trim();
        if value.is_empty() {
            return Err(format!("{field} is required"));
        }
        if value.chars().count() > max_len {
            return Err(format!("{field} exceeds {max_len} characters"));
        }
        if value.chars().any(char::is_control) {
            return Err(format!("{field} contains control characters"));
        }
        Ok(())
    }

    fn optional_identifier(value: Option<&str>, field: &str, max_len: usize) -> Result<(), String> {
        let Some(value) = value else {
            return Ok(());
        };
        required_identifier(value, field, max_len)
    }

    required_identifier(&input.user_id, "user_id", 128)?;
    required_identifier(&input.order_no, "order_no", 64)?;
    required_identifier(&input.gateway_order_id, "gateway_order_id", 128)?;
    required_identifier(&input.product_id, "product_id", 64)?;
    required_identifier(&input.pay_currency, "pay_currency", 3)?;
    if input.pay_currency.trim().chars().count() != 3
        || !input
            .pay_currency
            .trim()
            .chars()
            .all(|character| character.is_ascii_alphabetic())
    {
        return Err("pay_currency must be a 3-letter currency code".to_string());
    }

    let payment_method = canonicalize_payment_method(&input.payment_method)?;
    optional_identifier(input.payment_provider.as_deref(), "payment_provider", 64)?;
    optional_identifier(input.payment_channel.as_deref(), "payment_channel", 64)?;
    validate_payment_provider_channel_binding(
        &payment_method,
        input.payment_provider.as_deref(),
        input.payment_channel.as_deref(),
    )?;

    let is_admin_grant = payment_method == "admin_grant"
        && input
            .payment_provider
            .as_deref()
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("admin"))
        && input
            .payment_channel
            .as_deref()
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("manual"));
    if !input.amount_usd.is_finite() || input.amount_usd < 0.0 {
        return Err("amount_usd must be finite and non-negative".to_string());
    }
    if !input.pay_amount.is_finite() || input.pay_amount < 0.0 {
        return Err("pay_amount must be finite and non-negative".to_string());
    }
    if is_admin_grant {
        if !input.pay_currency.trim().eq_ignore_ascii_case("USD") {
            return Err("admin_grant orders must use USD as the settlement currency".to_string());
        }
        if input.amount_usd != 0.0 || input.pay_amount != 0.0 {
            return Err("admin_grant orders must have zero amounts".to_string());
        }
    } else if input.amount_usd <= 0.0 || input.pay_amount <= 0.0 {
        return Err("paid plan orders must have positive amounts".to_string());
    }
    if !input.exchange_rate.is_finite() || input.exchange_rate <= 0.0 {
        return Err("exchange_rate must be finite and positive".to_string());
    }
    if input.expires_at == DateTime::<Utc>::UNIX_EPOCH {
        return Err("expires_at must be a real deadline".to_string());
    }
    if !input.gateway_response.is_object() {
        return Err("gateway_response must be an object".to_string());
    }

    let Some(snapshot) = input.product_snapshot.as_object() else {
        return Err("product_snapshot must be an object".to_string());
    };
    let Some(snapshot_id) = snapshot.get("id").and_then(serde_json::Value::as_str) else {
        return Err("product_snapshot.id is required".to_string());
    };
    if snapshot_id.trim() != input.product_id.trim() {
        return Err("product_snapshot.id must match product_id".to_string());
    }
    crate::repository::billing::checked_plan_duration_days_from_snapshot(&input.product_snapshot)?;
    if let Some(max_active) = snapshot.get("max_active_per_user") {
        if max_active.as_i64().is_none_or(|value| value <= 0) {
            return Err("product_snapshot.max_active_per_user must be positive".to_string());
        }
    }
    if let Some(scope) = snapshot
        .get("purchase_limit_scope")
        .and_then(serde_json::Value::as_str)
    {
        if !matches!(scope, "active_period" | "lifetime" | "unlimited") {
            return Err("product_snapshot.purchase_limit_scope is invalid".to_string());
        }
    }
    let entitlements = snapshot
        .get("entitlements")
        .or_else(|| snapshot.get("entitlements_json"))
        .cloned()
        .unwrap_or_else(|| serde_json::json!([]));
    validate_plan_wallet_credit_entitlements(&entitlements)
}

/// Validate amounts read from a pending payment order before crediting it.
/// A zero-value order is valid only for the server-controlled admin grant
/// namespace; ordinary payment orders must always carry positive amounts.
pub fn validate_payment_order_credit_amounts(
    order_kind: &str,
    payment_method: &str,
    payment_provider: Option<&str>,
    payment_channel: Option<&str>,
    amount_usd: f64,
    pay_amount: Option<f64>,
) -> Result<(), String> {
    let is_admin_grant = order_kind.eq_ignore_ascii_case("plan_purchase")
        && payment_method.eq_ignore_ascii_case("admin_grant")
        && payment_provider.is_some_and(|value| value.trim().eq_ignore_ascii_case("admin"))
        && payment_channel.is_some_and(|value| value.trim().eq_ignore_ascii_case("manual"));
    if !amount_usd.is_finite() || amount_usd < 0.0 {
        return Err("payment order amount is invalid".to_string());
    }
    if pay_amount.is_some_and(|value| !value.is_finite() || value < 0.0) {
        return Err("payment order pay amount is invalid".to_string());
    }
    if is_admin_grant {
        if amount_usd != 0.0 || pay_amount.is_some_and(|value| value != 0.0) {
            return Err("admin_grant payment order amounts are invalid".to_string());
        }
    } else if amount_usd <= 0.0 || pay_amount.is_some_and(|value| value <= 0.0) {
        return Err("payment order amount is invalid".to_string());
    }
    Ok(())
}

const WALLET_CHECKOUT_SAFE_KEYS: &[&str] = &[
    "gateway",
    "display_name",
    "gateway_order_id",
    "payment_url",
    "payment_params",
    "submit_method",
    "qr_code",
    "expires_at",
    "pay_amount",
    "base_pay_amount",
    "fee_rate",
    "fee_amount",
    "pay_currency",
    "payment_channel",
    "payment_provider",
    "code_url",
    "h5_url",
    "jsapi",
    "publishable_key",
    "intent_id",
    "payment_method_types",
    "provider_label",
    "subject",
    "instructions",
    "callback_url",
    "return_url",
    "integration_status",
    "manual_credit",
];
const WALLET_CHECKOUT_SAFE_EPAY_PARAM_KEYS: &[&str] = &[
    "pid",
    "type",
    "out_trade_no",
    "notify_url",
    "return_url",
    "name",
    "money",
    "sign_type",
    "sign",
];
pub const WALLET_RECHARGE_CHECKOUT_CLAIM_LEASE_SECS: u64 = 120;

/// Project a stored payment-order response before it is persisted in
/// `payment_orders.gateway_response`.
///
/// Responses are untrusted input. Keep this projection in the data contract so
/// callers that bypass the HTTP handler cannot persist credentials, customer
/// data, or arbitrary nested JSON. Encrypted secret envelopes are kept.
pub fn project_payment_order_response(
    value: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let Some(object) = value.as_object() else {
        return Err("wallet recharge gateway response must be an object".to_string());
    };
    let mut projected = serde_json::Map::new();
    for key in WALLET_CHECKOUT_SAFE_KEYS {
        let Some(item) = object.get(*key) else {
            continue;
        };
        let item = match *key {
            "payment_method_types" => {
                let Some(values) = item.as_array() else {
                    continue;
                };
                let values = values
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(|value| serde_json::Value::String(value.to_string()))
                    .collect::<Vec<_>>();
                if values.is_empty() {
                    continue;
                }
                serde_json::Value::Array(values)
            }
            _ if *key == "payment_params" => {
                let Some(params) = item.as_object() else {
                    continue;
                };
                let mut safe_params = serde_json::Map::new();
                for param_key in WALLET_CHECKOUT_SAFE_EPAY_PARAM_KEYS {
                    if let Some(param_value) = params.get(*param_key) {
                        if param_value.is_string() {
                            safe_params.insert((*param_key).to_string(), param_value.clone());
                        }
                    }
                }
                if safe_params.is_empty() {
                    continue;
                }
                serde_json::Value::Object(safe_params)
            }
            _ if item.is_object() || item.is_array() => continue,
            _ => item.clone(),
        };
        projected.insert((*key).to_string(), item);
    }

    if let Some(encrypted) = object
        .get(STRIPE_CLIENT_SECRET_ENCRYPTED_KEY)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 8192)
    {
        projected.insert(
            STRIPE_CLIENT_SECRET_ENCRYPTED_KEY.to_string(),
            serde_json::Value::String(encrypted.to_string()),
        );
    }
    Ok(serde_json::Value::Object(projected))
}

pub fn redeem_code_refundable_amount(balance_bucket: &str, amount_usd: f64) -> f64 {
    if redeem_code_credits_recharge_balance(balance_bucket) {
        amount_usd
    } else {
        0.0
    }
}

pub fn validate_admin_redeem_code_batch_input(
    input: &CreateAdminRedeemCodeBatchInput,
) -> Result<(), String> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err("redeem code batch name is invalid".to_string());
    }
    if !input.amount_usd.is_finite() || input.amount_usd <= 0.0 {
        return Err("redeem code batch amount_usd must be finite and positive".to_string());
    }
    if !input.currency.trim().eq_ignore_ascii_case("USD") {
        return Err("redeem code batch currency must be USD".to_string());
    }
    if !matches!(input.balance_bucket.trim(), "gift" | "recharge") {
        return Err("redeem code batch balance_bucket must be gift or recharge".to_string());
    }
    if input.total_count == 0 || input.total_count > 5_000 {
        return Err("redeem code batch total_count must be between 1 and 5000".to_string());
    }
    if input
        .expires_at
        .is_some_and(|value| value == DateTime::<Utc>::UNIX_EPOCH)
    {
        return Err("redeem code batch expires_at must be a real deadline".to_string());
    }
    Ok(())
}

/// Validate a persisted redeem batch and the wallet arithmetic before any
/// credit is applied. Imported rows can bypass repository input validation,
/// so redemption must fail closed when either side contains invalid amounts.
pub fn validate_redeem_wallet_credit(
    balance_bucket: &str,
    amount_usd: f64,
    before_recharge: f64,
    before_gift: f64,
    before_total_recharged: f64,
) -> Result<(f64, f64, f64), String> {
    let balance_bucket = balance_bucket.trim();
    if !matches!(balance_bucket, "gift" | "recharge") {
        return Err("redeem code batch balance bucket is invalid".to_string());
    }
    if !amount_usd.is_finite() || amount_usd <= 0.0 {
        return Err("redeem code batch amount is invalid".to_string());
    }
    if !before_recharge.is_finite()
        || !before_gift.is_finite()
        || !before_total_recharged.is_finite()
        || before_gift < 0.0
        || before_total_recharged < 0.0
        || !(before_recharge + before_gift).is_finite()
    {
        return Err("wallet amount is invalid".to_string());
    }

    let after_recharge = if balance_bucket == "recharge" {
        before_recharge + amount_usd
    } else {
        before_recharge
    };
    let after_gift = if balance_bucket == "recharge" {
        before_gift
    } else {
        before_gift + amount_usd
    };
    let after_total_recharged = before_total_recharged + amount_usd;
    if !after_recharge.is_finite()
        || !after_gift.is_finite()
        || !after_total_recharged.is_finite()
        || !(after_recharge + after_gift).is_finite()
    {
        return Err("redeem wallet credit would overflow".to_string());
    }
    Ok((after_recharge, after_gift, after_total_recharged))
}

/// Validate a manual recharge and calculate the exact wallet values that may
/// be persisted. Manual recharges are also invoked by import and recovery
/// workflows, so the repository cannot rely on the admin HTTP validator.
pub fn validate_manual_wallet_recharge(
    amount_usd: f64,
    before_recharge: f64,
    before_gift: f64,
    before_total_recharged: f64,
) -> Result<(f64, f64), String> {
    if !amount_usd.is_finite() || amount_usd <= 0.0 {
        return Err("manual recharge amount must be finite and positive".to_string());
    }
    if !before_recharge.is_finite()
        || !before_gift.is_finite()
        || before_gift < 0.0
        || !before_total_recharged.is_finite()
        || before_total_recharged < 0.0
        || !(before_recharge + before_gift).is_finite()
    {
        return Err("wallet amount is invalid for manual recharge".to_string());
    }

    let after_recharge = before_recharge + amount_usd;
    let after_total_recharged = before_total_recharged + amount_usd;
    if !after_recharge.is_finite()
        || !after_total_recharged.is_finite()
        || !(after_recharge + before_gift).is_finite()
    {
        return Err("manual recharge would overflow wallet amounts".to_string());
    }
    Ok((after_recharge, after_total_recharged))
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum RedeemWalletCodeOutcome {
    Redeemed {
        wallet: StoredWalletSnapshot,
        order: StoredAdminPaymentOrder,
        amount_usd: f64,
        batch_name: String,
    },
    InvalidCode,
    CodeNotFound,
    CodeDisabled,
    BatchDisabled,
    CodeExpired,
    CodeRedeemed,
    WalletInactive,
}
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[allow(clippy::large_enum_variant)]
pub struct CreatePlanPurchaseOrderInput {
    pub preferred_wallet_id: Option<String>,
    pub user_id: String,
    pub amount_usd: f64,
    pub pay_amount: f64,
    pub pay_currency: String,
    pub exchange_rate: f64,
    pub payment_method: String,
    pub payment_provider: Option<String>,
    pub payment_channel: Option<String>,
    pub gateway_order_id: String,
    pub gateway_response: serde_json::Value,
    pub order_no: String,
    pub product_id: String,
    pub product_snapshot: serde_json::Value,
    pub expires_at: DateTime<Utc>,
}

impl std::fmt::Debug for CreatePlanPurchaseOrderInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CreatePlanPurchaseOrderInput")
            .field("preferred_wallet_id", &self.preferred_wallet_id)
            .field("user_id", &self.user_id)
            .field("amount_usd", &self.amount_usd)
            .field("payment_method", &self.payment_method)
            .field("payment_provider", &self.payment_provider)
            .field("payment_channel", &self.payment_channel)
            .field("gateway_order_id", &self.gateway_order_id)
            .field("gateway_response", &WALLET_REDACTED_DEBUG_VALUE)
            .field("order_no", &self.order_no)
            .field("product_id", &self.product_id)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum CreatePlanPurchaseOrderOutcome {
    Created(StoredAdminPaymentOrder),
    WalletInactive,
    ActivePlanLimitReached,
}
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum WalletMutationOutcome<T> {
    Applied(T),
    NotFound,
    Invalid(String),
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct AdjustWalletBalanceInput {
    pub wallet_id: String,
    pub amount_usd: f64,
    pub balance_type: String,
    pub operator_id: Option<String>,
    pub description: Option<String>,
    #[serde(default)]
    pub clamp_deduction_to_available_balance: bool,
    #[serde(default)]
    pub batch_context: Option<AdminUserWalletBalanceBatchContext>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct AdminUserWalletBalanceBatchContext {
    pub admin_user_id: String,
    pub idempotency_key: String,
    pub user_id: String,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct PrepareAdminUserWalletBalanceBatchInput {
    pub admin_user_id: String,
    pub idempotency_key: String,
    pub request_fingerprint: String,
    pub target_user_ids: Vec<String>,
    pub missing_user_ids: Vec<String>,
    pub warnings: Vec<serde_json::Value>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct StoredAdminUserWalletBalanceBatch {
    pub admin_user_id: String,
    pub idempotency_key: String,
    pub request_fingerprint: String,
    pub target_user_ids: Vec<String>,
    pub missing_user_ids: Vec<String>,
    pub warnings: Vec<serde_json::Value>,
    pub user_outcomes: std::collections::BTreeMap<String, AdminUserWalletBalanceBatchUserOutcome>,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub enum PrepareAdminUserWalletBalanceBatchOutcome {
    Ready(StoredAdminUserWalletBalanceBatch),
    Conflict,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "status", content = "reason", rename_all = "snake_case")]
pub enum AdminUserWalletBalanceBatchUserOutcome {
    Succeeded,
    Failed(String),
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct AdjustWalletBalanceInBatchInput {
    pub admin_user_id: String,
    pub idempotency_key: String,
    pub user_id: String,
    pub adjustment: AdjustWalletBalanceInput,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct CreateManualWalletRechargeInput {
    pub wallet_id: String,
    pub amount_usd: f64,
    pub payment_method: String,
    pub operator_id: Option<String>,
    pub description: Option<String>,
    pub order_no: String,
}
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]

pub struct CreditAdminPaymentOrderInput {
    pub order_id: String,
    pub gateway_order_id: Option<String>,
    pub pay_amount: Option<f64>,
    pub pay_currency: Option<String>,
    pub exchange_rate: Option<f64>,
    pub gateway_response_patch: Option<serde_json::Value>,
    pub operator_id: Option<String>,
}

impl std::fmt::Debug for CreditAdminPaymentOrderInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CreditAdminPaymentOrderInput")
            .field("order_id", &self.order_id)
            .field("gateway_order_id", &self.gateway_order_id)
            .field("pay_amount", &self.pay_amount)
            .field("pay_currency", &self.pay_currency)
            .field("exchange_rate", &self.exchange_rate)
            .field(
                "gateway_response_patch",
                &wallet_redacted_debug_option(&self.gateway_response_patch),
            )
            .field("operator_id", &self.operator_id)
            .finish()
    }
}

#[async_trait]
pub trait WalletReadRepository: Send + Sync {
    async fn find(
        &self,
        key: WalletLookupKey<'_>,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn update_auth_user_wallet_limit_mode(
        &self,
        user_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn update_auth_api_key_wallet_limit_mode(
        &self,
        api_key_id: &str,
        limit_mode: &str,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn initialize_auth_user_wallet(
        &self,
        user_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    /// Atomically initialize a user wallet and report whether this call won
    /// the create race. Implementations that cannot provide the creation bit
    /// must fail explicitly; callers use it to decide whether compensation is
    /// allowed during an aggregate import rollback.
    async fn initialize_auth_user_wallet_with_outcome(
        &self,
        user_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<InitializeAuthWalletOutcome>, crate::DataLayerError> {
        let _ = (user_id, initial_gift_usd, unlimited);
        Err(crate::DataLayerError::InvalidInput(
            "atomic user wallet initialization is not available".to_string(),
        ))
    }

    async fn initialize_auth_api_key_wallet(
        &self,
        api_key_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    /// Atomically initialize an API-key wallet and report whether this call
    /// created the row. See the user-wallet variant for the rollback contract.
    async fn initialize_auth_api_key_wallet_with_outcome(
        &self,
        api_key_id: &str,
        initial_gift_usd: f64,
        unlimited: bool,
    ) -> Result<Option<InitializeAuthWalletOutcome>, crate::DataLayerError> {
        let _ = (api_key_id, initial_gift_usd, unlimited);
        Err(crate::DataLayerError::InvalidInput(
            "atomic API-key wallet initialization is not available".to_string(),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    async fn update_auth_user_wallet_snapshot(
        &self,
        user_id: &str,
        balance: f64,
        gift_balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_recharged: f64,
        total_consumed: f64,
        total_refunded: f64,
        total_adjusted: f64,
        updated_at: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    #[allow(clippy::too_many_arguments)]
    async fn update_auth_api_key_wallet_snapshot(
        &self,
        api_key_id: &str,
        balance: f64,
        gift_balance: f64,
        limit_mode: &str,
        currency: &str,
        status: &str,
        total_recharged: f64,
        total_consumed: f64,
        total_refunded: f64,
        total_adjusted: f64,
        updated_at: Option<u64>,
    ) -> Result<Option<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn list_wallets_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn list_wallets_by_api_key_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<Vec<StoredWalletSnapshot>, crate::DataLayerError>;

    async fn list_admin_wallets(
        &self,
        query: &AdminWalletListQuery,
    ) -> Result<StoredAdminWalletListPage, crate::DataLayerError>;

    async fn list_admin_wallet_ledger(
        &self,
        query: &AdminWalletLedgerQuery,
    ) -> Result<StoredAdminWalletLedgerPage, crate::DataLayerError>;
    async fn list_admin_wallet_transactions(
        &self,
        wallet_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<StoredAdminWalletTransactionPage, crate::DataLayerError>;

    async fn find_admin_wallet_transaction(
        &self,
        wallet_id: &str,
        transaction_id: &str,
    ) -> Result<Option<StoredAdminWalletTransaction>, crate::DataLayerError>;

    async fn find_wallet_today_usage(
        &self,
        wallet_id: &str,
        billing_timezone: &str,
    ) -> Result<Option<StoredWalletDailyUsageLedger>, crate::DataLayerError>;

    async fn list_wallet_daily_usage_history(
        &self,
        wallet_id: &str,
        billing_timezone: &str,
        limit: usize,
    ) -> Result<StoredWalletDailyUsageLedgerPage, crate::DataLayerError>;
    async fn list_admin_payment_orders(
        &self,
        query: &AdminPaymentOrderListQuery,
    ) -> Result<StoredAdminPaymentOrderPage, crate::DataLayerError>;

    async fn find_admin_payment_order(
        &self,
        order_id: &str,
    ) -> Result<Option<StoredAdminPaymentOrder>, crate::DataLayerError>;

    async fn list_wallet_payment_orders_by_user_id(
        &self,
        user_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<StoredAdminPaymentOrderPage, crate::DataLayerError>;
    async fn count_pending_payment_orders_by_user_id(
        &self,
        user_id: &str,
    ) -> Result<u64, crate::DataLayerError>;

    async fn find_wallet_payment_order_by_user_id(
        &self,
        user_id: &str,
        order_id: &str,
    ) -> Result<Option<StoredAdminPaymentOrder>, crate::DataLayerError>;

    async fn find_pending_plan_purchase_order_by_user_id(
        &self,
        user_id: &str,
        product_id: &str,
    ) -> Result<Option<StoredAdminPaymentOrder>, crate::DataLayerError>;

    /// Finds any payment order by its globally unique merchant order number.
    async fn find_payment_order_by_order_no(
        &self,
        order_no: &str,
    ) -> Result<Option<StoredAdminPaymentOrder>, crate::DataLayerError> {
        let _ = order_no;
        Ok(None)
    }
    async fn list_admin_redeem_code_batches(
        &self,
        query: &AdminRedeemCodeBatchListQuery,
    ) -> Result<StoredAdminRedeemCodeBatchPage, crate::DataLayerError>;

    async fn find_admin_redeem_code_batch(
        &self,
        batch_id: &str,
    ) -> Result<Option<StoredAdminRedeemCodeBatch>, crate::DataLayerError>;

    async fn list_admin_redeem_codes(
        &self,
        query: &AdminRedeemCodeListQuery,
    ) -> Result<StoredAdminRedeemCodePage, crate::DataLayerError>;
}

#[async_trait]
pub trait WalletWriteRepository: Send + Sync {
    /// Delete one wallet identified by its exact id and owner, but only when it has no
    /// financial or usage references. This is reserved for compensating a wallet created by
    /// an operation that has not completed; it must never be used to erase an established
    /// wallet by owner lookup alone.
    async fn delete_wallet_if_unreferenced(
        &self,
        wallet_id: &str,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, crate::DataLayerError>;

    /// Delete a wallet only when its complete persisted snapshot still matches
    /// the snapshot captured by the compensating operation and it has no
    /// financial, usage, or redemption references.  Unlike the zero-balance
    /// helper above, this is intentionally suitable for rolling back an
    /// imported wallet whose snapshot contains a non-zero balance.
    async fn delete_wallet_if_snapshot_matches_and_unreferenced(
        &self,
        expected: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, crate::DataLayerError>;

    /// Restore an existing wallet to its pre-import snapshot only when the
    /// persisted row still exactly matches the post-import snapshot captured
    /// by the same operation.  Implementations must perform the compare and
    /// update while holding the wallet row/lifecycle lock; a mismatch, missing
    /// row, or owner mismatch returns `false` without changing the wallet.
    async fn restore_wallet_if_snapshot_matches(
        &self,
        before: &StoredWalletSnapshot,
        after: &StoredWalletSnapshot,
        owner: WalletLookupKey<'_>,
    ) -> Result<bool, crate::DataLayerError>;

    /// Remove the exact user wallet created during an incomplete authentication provisioning
    /// flow, but only when it is still an untouched initial wallet. Requiring both the wallet id
    /// and owner prevents a failed initializer from deleting a wallet created concurrently by a
    /// different operation.
    async fn delete_provisional_auth_user_wallet(
        &self,
        wallet_id: &str,
        user_id: &str,
    ) -> Result<bool, crate::DataLayerError>;
    async fn create_plan_purchase_order(
        &self,
        input: CreatePlanPurchaseOrderInput,
    ) -> Result<CreatePlanPurchaseOrderOutcome, crate::DataLayerError> {
        let _ = input;
        Err(crate::DataLayerError::InvalidInput(
            "plan purchase order creation is not available".to_string(),
        ))
    }
    async fn adjust_wallet_balance(
        &self,
        input: AdjustWalletBalanceInput,
    ) -> Result<
        Option<(StoredWalletSnapshot, Option<StoredAdminWalletTransaction>)>,
        crate::DataLayerError,
    >;

    async fn prepare_admin_user_wallet_balance_batch(
        &self,
        _input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> Result<PrepareAdminUserWalletBalanceBatchOutcome, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidInput(
            "idempotent admin wallet batches are not available".to_string(),
        ))
    }

    async fn get_admin_user_wallet_balance_batch(
        &self,
        _admin_user_id: &str,
        _idempotency_key: &str,
        _request_fingerprint: &str,
    ) -> Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidInput(
            "idempotent admin wallet batches are not available".to_string(),
        ))
    }

    async fn adjust_admin_user_wallet_balance_batch_user(
        &self,
        _input: AdjustWalletBalanceInBatchInput,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidInput(
            "idempotent admin wallet batches are not available".to_string(),
        ))
    }

    async fn record_admin_user_wallet_balance_batch_failure(
        &self,
        _admin_user_id: &str,
        _idempotency_key: &str,
        _user_id: &str,
        _reason: &str,
    ) -> Result<AdminUserWalletBalanceBatchUserOutcome, crate::DataLayerError> {
        Err(crate::DataLayerError::InvalidInput(
            "idempotent admin wallet batches are not available".to_string(),
        ))
    }

    async fn create_manual_wallet_recharge(
        &self,
        input: CreateManualWalletRechargeInput,
    ) -> Result<Option<(StoredWalletSnapshot, StoredAdminPaymentOrder)>, crate::DataLayerError>;
    async fn credit_admin_payment_order(
        &self,
        input: CreditAdminPaymentOrderInput,
    ) -> Result<WalletMutationOutcome<(StoredAdminPaymentOrder, bool)>, crate::DataLayerError>;

    async fn create_admin_redeem_code_batch(
        &self,
        input: CreateAdminRedeemCodeBatchInput,
    ) -> Result<CreateAdminRedeemCodeBatchResult, crate::DataLayerError>;

    async fn disable_admin_redeem_code_batch(
        &self,
        input: DisableAdminRedeemCodeBatchInput,
    ) -> Result<WalletMutationOutcome<StoredAdminRedeemCodeBatch>, crate::DataLayerError>;

    async fn delete_admin_redeem_code_batch(
        &self,
        input: DeleteAdminRedeemCodeBatchInput,
    ) -> Result<WalletMutationOutcome<StoredAdminRedeemCodeBatch>, crate::DataLayerError>;

    async fn disable_admin_redeem_code(
        &self,
        input: DisableAdminRedeemCodeInput,
    ) -> Result<WalletMutationOutcome<StoredAdminRedeemCode>, crate::DataLayerError>;

    async fn redeem_wallet_code(
        &self,
        input: RedeemWalletCodeInput,
    ) -> Result<RedeemWalletCodeOutcome, crate::DataLayerError>;
}

pub trait WalletRepository: WalletReadRepository + WalletWriteRepository + Send + Sync {}

impl<T> WalletRepository for T where T: WalletReadRepository + WalletWriteRepository + Send + Sync {}
