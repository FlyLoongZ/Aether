//! Admin-visible projections of stored rows.
//!
//! These are read models the admin HTTP surface renders verbatim and the
//! wallet/finance query layer builds. They live here because a handler crate
//! owning them would make the runtime layer depend on a handler family.

/// One admin-visible row of the payment-callback log.
/// `payload`, `callback_key`, `payload_hash` and `error_message` are raw provider
/// data, so `Debug` prints `[REDACTED]` by hand as `StoredAdminPaymentCallback`
/// does. `Serialize` and `Deserialize` stay derived for the test store.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GatewayAdminPaymentCallbackView {
    pub id: String,
    pub payment_order_id: Option<String>,
    pub payment_method: String,
    pub callback_key: String,
    pub order_no: Option<String>,
    pub gateway_order_id: Option<String>,
    pub payload_hash: Option<String>,
    pub signature_valid: bool,
    pub status: String,
    pub payload: Option<serde_json::Value>,
    pub error_message: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub processed_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl std::fmt::Debug for GatewayAdminPaymentCallbackView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GatewayAdminPaymentCallbackView")
            .field("id", &self.id)
            .field("payment_order_id", &self.payment_order_id)
            .field("payment_method", &self.payment_method)
            .field("callback_key", &"[REDACTED]")
            .field("order_no", &self.order_no)
            .field("gateway_order_id", &self.gateway_order_id)
            .field(
                "payload_hash",
                &self.payload_hash.as_ref().map(|_| "[REDACTED]"),
            )
            .field("signature_valid", &self.signature_valid)
            .field("status", &self.status)
            .field("payload", &self.payload.as_ref().map(|_| "[REDACTED]"))
            .field(
                "error_message",
                &self.error_message.as_ref().map(|_| "[REDACTED]"),
            )
            .field("created_at", &self.created_at)
            .field("processed_at", &self.processed_at)
            .finish()
    }
}

/// The data layer's callback row, narrowed to the admin view.
/// The impl lives here because `From` is foreign and `AdminPaymentCallbackRecord`
/// is a data-contract type; only the target is local. Every field is carried
/// across verbatim, redaction lives in `Debug`.
impl From<aether_data_contracts::repository::wallet::AdminPaymentCallbackRecord>
    for GatewayAdminPaymentCallbackView
{
    fn from(value: aether_data_contracts::repository::wallet::AdminPaymentCallbackRecord) -> Self {
        Self {
            id: value.id,
            payment_order_id: value.payment_order_id,
            payment_method: value.payment_method,
            callback_key: value.callback_key,
            order_no: value.order_no,
            gateway_order_id: value.gateway_order_id,
            payload_hash: value.payload_hash,
            signature_valid: value.signature_valid,
            status: value.status,
            payload: value.payload,
            error_message: value.error_message,
            created_at: value.created_at,
            processed_at: value.processed_at,
        }
    }
}
