use aether_admin_api::AdminRequestContext;
use aether_contracts::handler_values::query_param_value;
use aether_contracts::{rfc3339_utc, rfc3339_utc_opt};
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

const ADMIN_PAYMENTS_DATA_UNAVAILABLE_DETAIL: &str = "Admin payments data unavailable";

pub(super) fn build_admin_payments_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_PAYMENTS_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}

pub(super) fn build_admin_payments_bad_request_response(
    detail: impl Into<String>,
) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(super) fn build_admin_payments_backend_unavailable_response(
    detail: impl Into<String>,
) -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

pub(super) fn build_admin_payment_order_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "Payment order not found" })),
    )
        .into_response()
}

pub(super) fn build_admin_payment_orders_page_response(
    items: Vec<serde_json::Value>,
    total: u64,
    limit: usize,
    offset: usize,
) -> Response<Body> {
    Json(json!({
        "items": items,
        "total": total,
        "limit": limit,
        "offset": offset,
    }))
    .into_response()
}

pub(super) fn parse_admin_payments_limit(query: Option<&str>) -> Result<usize, String> {
    match query_param_value(query, "limit") {
        Some(value) => {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| "limit must be an integer between 1 and 200".to_string())?;
            if (1..=200).contains(&parsed) {
                Ok(parsed)
            } else {
                Err("limit must be an integer between 1 and 200".to_string())
            }
        }
        None => Ok(50),
    }
}

pub(super) fn parse_admin_payments_offset(query: Option<&str>) -> Result<usize, String> {
    match query_param_value(query, "offset") {
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| "offset must be a non-negative integer".to_string()),
        None => Ok(0),
    }
}

pub(super) fn admin_payment_order_id_from_detail_path(request_path: &str) -> Option<String> {
    request_path
        .strip_prefix("/api/admin/payments/orders/")?
        .trim()
        .trim_matches('/')
        .split('/')
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .filter(|value| !value.contains('/'))
        .map(ToOwned::to_owned)
}
pub(super) fn admin_payment_operator_id(
    request_context: &AdminRequestContext<'_>,
) -> Option<String> {
    request_context
        .decision()
        .and_then(|decision| decision.admin_principal.as_ref())
        .map(|principal| principal.user_id.clone())
}

pub(super) fn admin_payment_effective_status(
    status: &str,
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
) -> String {
    if status == "pending" && expires_at.is_some_and(|value| value <= chrono::Utc::now()) {
        "expired".to_string()
    } else {
        status.to_string()
    }
}

fn admin_payment_bounded_string(value: &Value, max_chars: usize) -> Option<Value> {
    let value = value.as_str()?.trim();
    (!value.is_empty() && value.chars().count() <= max_chars)
        .then(|| Value::String(value.to_string()))
}

fn admin_payment_identifier(value: &Value, max_chars: usize) -> Option<Value> {
    let value = value.as_str()?.trim();
    (!value.is_empty()
        && value.chars().count() <= max_chars
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-')))
    .then(|| Value::String(value.to_string()))
}

fn admin_payment_order_response_field(key: &str, value: &Value) -> Option<Value> {
    match key {
        "gateway" | "submit_method" | "payment_channel" => admin_payment_identifier(value, 64),
        "pay_currency" => admin_payment_identifier(value, 16),
        "display_name" | "provider_label" => admin_payment_bounded_string(value, 128),
        "gateway_order_id" | "intent_id" => admin_payment_bounded_string(value, 256),
        "expires_at" => admin_payment_bounded_string(value, 64),
        "pay_amount" | "base_pay_amount" | "fee_rate" | "fee_amount" => {
            value.is_number().then(|| value.clone())
        }
        "manual_credit" => value.as_bool().map(Value::Bool),
        "payment_method_types" => {
            let values = value.as_array()?;
            if values.len() > 16 {
                return None;
            }
            values
                .iter()
                .map(|value| admin_payment_identifier(value, 64))
                .collect::<Option<Vec<_>>>()
                .map(Value::Array)
        }
        _ => None,
    }
}

/// Project a stored payment-order response down to the fields an operator may read.
///
/// The response is arbitrary JSON and may carry credentials or signed tokens.
/// Every admin view renders it through this allowlist.
///
/// Public because the allowlist is a security boundary that
/// `aether-domain-users` also needs when it echoes a credited order; a second
/// copy of it is a leak waiting to happen, not a cosmetic difference.
pub fn admin_payment_order_response_projection(value: Option<&Value>) -> Value {
    let Some(object) = value.and_then(Value::as_object) else {
        return Value::Null;
    };
    Value::Object(
        object
            .iter()
            .filter_map(|(key, value)| {
                admin_payment_order_response_field(key, value).map(|value| (key.clone(), value))
            })
            .collect(),
    )
}
pub(super) fn build_admin_payment_order_payload(
    record: &aether_data_contracts::repository::wallet::AdminWalletPaymentOrderRecord,
) -> serde_json::Value {
    json!({
        "id": record.id,
        "order_no": record.order_no,
        "wallet_id": record.wallet_id,
        "user_id": record.user_id,
        "amount_usd": record.amount_usd,
        "pay_amount": record.pay_amount,
        "pay_currency": record.pay_currency,
        "exchange_rate": record.exchange_rate,
        "refunded_amount_usd": record.refunded_amount_usd,
        "refundable_amount_usd": record.refundable_amount_usd,
        "payment_method": record.payment_method,
        "gateway_order_id": record.gateway_order_id,
        "gateway_response": admin_payment_order_response_projection(record.gateway_response.as_ref()),
        "has_gateway_response": record.gateway_response.is_some(),
        "status": admin_payment_effective_status(&record.status, record.expires_at),
        "created_at": rfc3339_utc(record.created_at),
        "paid_at": rfc3339_utc_opt(record.paid_at),
        "credited_at": rfc3339_utc_opt(record.credited_at),
        "expires_at": rfc3339_utc_opt(record.expires_at),
    })
}
#[cfg(test)]
mod tests {
    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0).expect("valid test instant")
    }

    use super::build_admin_payment_order_payload;
    use aether_data_contracts::repository::wallet::AdminWalletPaymentOrderRecord;
    use serde_json::json;

    #[test]
    fn admin_payment_order_projection_excludes_replayable_gateway_fields() {
        let record = AdminWalletPaymentOrderRecord {
            id: "order-1".to_string(),
            order_no: "merchant-order-1".to_string(),
            wallet_id: "wallet-1".to_string(),
            user_id: Some("user-1".to_string()),
            amount_usd: 10.0,
            pay_amount: Some(72.0),
            pay_currency: Some("CNY".to_string()),
            exchange_rate: Some(7.2),
            refunded_amount_usd: 0.0,
            refundable_amount_usd: 0.0,
            payment_method: "stripe".to_string(),
            gateway_order_id: Some("pi_1".to_string()),
            status: "pending".to_string(),
            gateway_response: Some(json!({
                "gateway": "stripe",
                "intent_id": "pi_1",
                "client_secret": "pi_1_secret_replayable",
                "payment_url": "https://pay.example/checkout?token=secret",
                "payment_params": {"sign": "signed-secret"},
                "customer_email": "payer@example.com"
            })),
            created_at: ts(1),
            paid_at: None,
            credited_at: None,
            expires_at: None,
        };

        let payload = build_admin_payment_order_payload(&record);
        assert_eq!(payload["has_gateway_response"], true);
        assert_eq!(
            payload.pointer("/gateway_response/gateway"),
            Some(&json!("stripe"))
        );
        assert_eq!(
            payload.pointer("/gateway_response/intent_id"),
            Some(&json!("pi_1"))
        );
        for key in [
            "client_secret",
            "payment_url",
            "payment_params",
            "customer_email",
        ] {
            assert!(payload
                .pointer(&format!("/gateway_response/{key}"))
                .is_none());
        }
    }

    #[test]
    fn admin_payment_order_projection_rejects_nested_or_mistyped_safe_fields() {
        let mut record = AdminWalletPaymentOrderRecord {
            id: "order-1".to_string(),
            order_no: "merchant-order-1".to_string(),
            wallet_id: "wallet-1".to_string(),
            user_id: Some("user-1".to_string()),
            amount_usd: 10.0,
            pay_amount: Some(72.0),
            pay_currency: Some("CNY".to_string()),
            exchange_rate: Some(7.2),
            refunded_amount_usd: 0.0,
            refundable_amount_usd: 0.0,
            payment_method: "stripe".to_string(),
            gateway_order_id: Some("pi_1".to_string()),
            status: "pending".to_string(),
            gateway_response: None,
            created_at: ts(1),
            paid_at: None,
            credited_at: None,
            expires_at: None,
        };
        record.gateway_response = Some(json!({
            "gateway": {"client_secret": "secret-in-nested-object"},
            "intent_id": ["pi_1", "secret-in-array"],
            "payment_method_types": ["card", {"secret": "nested"}],
            "manual_credit": "secret-in-string",
        }));

        let encoded = build_admin_payment_order_payload(&record).to_string();
        assert!(!encoded.contains("secret-in-nested-object"));
        assert!(!encoded.contains("secret-in-array"));
        assert!(!encoded.contains("nested"));
        assert!(!encoded.contains("secret-in-string"));
    }
}
