//! The `/api/wallet/**` route kinds, their payload builders and the primitives
//! they share.
//!
//! `wallet/` holds the five handler modules, `primitives` (the leaf every one of
//! them reads), `dispatch` (the route-kind switch `support.rs` calls) and
//! `test_support` (the two process-level order stores the test build stands in
//! with).
//!
//! `primitives` is `pub(crate)` because the sibling [`crate::payment`] family reads
//! the same leaf: `payment/shared` normalises callback fields with
//! `wallet_normalize_optional_string_field`, and the recharge and callback paths
//! share the "no data writer" gate and the two composed writes.

#[cfg(any(test, feature = "testkit"))]
#[path = "wallet/test_support.rs"]
mod test_support;
#[cfg(any(test, feature = "testkit"))]
pub(crate) use self::test_support::wallet_test_recharge_store;
#[cfg(any(test, feature = "testkit"))]
use self::test_support::{
    record_wallet_test_recharge, record_wallet_test_refund, wallet_test_recharge_order_by_id,
    wallet_test_recharge_order_by_order_no, wallet_test_recharge_orders_for_user,
    wallet_test_refund_by_id, wallet_test_refund_by_idempotency, wallet_test_refunds_for_wallet,
    wallet_test_reserved_refund_amount,
};
#[path = "wallet/dispatch.rs"]
pub mod dispatch;
#[path = "wallet/flow.rs"]
mod flow;
#[path = "wallet/primitives.rs"]
pub(crate) mod primitives;
#[path = "wallet/reads.rs"]
mod reads;
#[path = "wallet/recharge.rs"]
mod recharge;
#[path = "wallet/redeem.rs"]
mod redeem;
#[path = "wallet/refunds.rs"]
mod refunds;

pub(crate) use self::primitives::{
    build_wallet_recharge_storage_unavailable_response,
    build_wallet_refund_storage_unavailable_response, has_database_wallet_data_writer,
    process_payment_callback, redeem_wallet_code, resolve_wallet_request_scope,
    wallet_normalize_optional_string_field, wallet_timezone, WalletRequestScope,
    WALLET_SAFE_GATEWAY_RESPONSE_KEYS,
};

// The four builders `ccswitch` and `dashboard_filters` read outside this family.
pub use self::reads::{
    build_wallet_balance_payload_for_auth_scope, build_wallet_balance_payload_for_user,
    build_wallet_live_today_usage_payload_for_api_key,
    build_wallet_live_today_usage_payload_for_user,
};

// The checkout/instruction projections `billing` composes with plan purchases.
pub use self::recharge::{
    prepare_billing_gateway_response_for_storage, prepare_wallet_gateway_response_for_storage,
    resolve_direct_gateway_channel, sanitize_wallet_gateway_response,
    wallet_payment_instructions_from_checkout, wallet_payment_instructions_from_stored,
    DirectGatewayChannelConfig,
};

// The checkout-race predicates the app-side Stripe tests drive directly; the
// three paths that need an `AppState` stayed in `support/wallet/host.rs`.
#[cfg(any(test, feature = "testkit"))]
pub use self::recharge::{
    wallet_recharge_order_is_settled, wallet_recharge_replay_payment_instructions,
    WALLET_RECHARGE_ORDER_KIND,
};

#[cfg(test)]
mod tests {
    use super::{
        build_wallet_recharge_storage_unavailable_response,
        build_wallet_refund_storage_unavailable_response,
    };
    use axum::body::to_bytes;
    use axum::http;
    use serde_json::json;

    #[tokio::test]
    async fn wallet_recharge_storage_unavailable_response_is_explicit_local_503() {
        let response = build_wallet_recharge_storage_unavailable_response();

        assert_eq!(response.status(), http::StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body should read");
        let payload: serde_json::Value =
            serde_json::from_slice(&body).expect("json body should parse");
        assert_eq!(payload, json!({ "detail": "服务暂不可用，请稍后重试" }));
    }

    #[tokio::test]
    async fn wallet_refund_storage_unavailable_response_is_explicit_local_503() {
        let response = build_wallet_refund_storage_unavailable_response();

        assert_eq!(response.status(), http::StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body should read");
        let payload: serde_json::Value =
            serde_json::from_slice(&body).expect("json body should parse");
        assert_eq!(payload, json!({ "detail": "服务暂不可用，请稍后重试" }));
    }
}
