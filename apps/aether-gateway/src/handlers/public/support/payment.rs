//! The payment family's home in the app: two re-exports and the `AppState` tests.
//!
//! `aether-public-wallet::payment` owns the code — the five provider callbacks,
//! the generic HMAC callback and the credit path. What is left here is boundary:
//!
//! * the entry point `handlers/public/support.rs` calls
//!   (`maybe_build_local_payment_callback_response`);
//! * a `payment_epay` module, because `billing.rs` reaches
//!   `super::support_payment::payment_epay::{build_epay_checkout_url,
//!   epay_callback_base_url, load_epay_config, resolve_epay_channel,
//!   EpayCheckoutInput}` for EPay plan purchases;
//! * the three `payment/repository.rs` tests that build an `AppState`.
//!
//! Nothing here decides anything.

/// The EPay config and checkout vocabulary `billing` shares with wallet recharge.
///
/// A module rather than five re-exports because `billing.rs` spells the path, and
/// the path is what this shim exists to keep. Every name is the crate's.
pub(super) mod payment_epay {}

pub(super) use aether_public_wallet::payment::maybe_build_local_payment_callback_response;

#[cfg(test)]
mod tests {
    use aether_data_contracts::repository::wallet::ProcessPaymentCallbackOutcome;
    use aether_public_wallet::payment::{
        handle_payment_callback_with_wallet_repository,
        reconcile_payment_callback_referral_rewards, NormalizedPaymentCallbackRequest,
        PAYMENT_CALLBACK_STORAGE_UNAVAILABLE_DETAIL,
    };
    use axum::body::to_bytes;
    use axum::http::{HeaderMap, Method, Uri};
    use serde_json::json;

    use crate::control::GatewayPublicRequestContext;
    use crate::AppState;

    #[tokio::test]
    async fn payment_callback_repository_handler_returns_explicit_503_without_wallet_writer() {
        let state = AppState::new().expect("state should build");
        let request_context = GatewayPublicRequestContext::from_request_parts(
            "trace-payment-callback-wallet-writer-missing",
            &Method::POST,
            &"/api/payment/callback/manual"
                .parse::<Uri>()
                .expect("uri should parse"),
            &HeaderMap::new(),
            None,
        );
        let payload = NormalizedPaymentCallbackRequest {
            callback_key: "callback-key-1".to_string(),
            order_no: Some("order-no-1".to_string()),
            gateway_order_id: Some("gateway-order-1".to_string()),
            amount_usd: 10.0,
            pay_amount: Some(10.0),
            pay_currency: Some("USD".to_string()),
            exchange_rate: Some(1.0),
            payload: json!({ "status": "paid" }),
        };

        let response = handle_payment_callback_with_wallet_repository(
            &state,
            "manual",
            &request_context,
            &payload,
            true,
        )
        .await;

        assert_eq!(response.status(), http::StatusCode::SERVICE_UNAVAILABLE);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body should read");
        let payload: serde_json::Value =
            serde_json::from_slice(&body).expect("json body should parse");
        assert_eq!(
            payload,
            json!({ "detail": PAYMENT_CALLBACK_STORAGE_UNAVAILABLE_DETAIL })
        );
    }

    #[tokio::test]
    async fn generic_repository_entrypoint_rejects_official_payment_providers() {
        let state = AppState::new().expect("state should build");
        let request_context = GatewayPublicRequestContext::from_request_parts(
            "trace-official-payment-callback-bypass",
            &Method::POST,
            &"/api/payment/callback/alipay"
                .parse::<Uri>()
                .expect("uri should parse"),
            &HeaderMap::new(),
            None,
        );
        let payload = NormalizedPaymentCallbackRequest {
            callback_key: "callback-key-1".to_string(),
            order_no: Some("order-no-1".to_string()),
            gateway_order_id: Some("gateway-order-1".to_string()),
            amount_usd: 10.0,
            pay_amount: Some(10.0),
            pay_currency: Some("USD".to_string()),
            exchange_rate: Some(1.0),
            payload: json!({ "status": "paid" }),
        };

        for provider in ["alipay", "wxpay", "stripe", "epay"] {
            let response = handle_payment_callback_with_wallet_repository(
                &state,
                provider,
                &request_context,
                &payload,
                true,
            )
            .await;
            assert_eq!(response.status(), http::StatusCode::NOT_FOUND);
        }
    }

    #[tokio::test]
    async fn processed_callback_without_order_link_is_not_acknowledged() {
        let state = AppState::new().expect("state should build");

        assert!(
            !reconcile_payment_callback_referral_rewards(
                &state,
                &ProcessPaymentCallbackOutcome::DuplicateProcessed { order_id: None },
                "stripe",
            )
            .await
        );
    }
}
