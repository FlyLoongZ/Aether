//! The payment family's `AppState` tests, and nothing else.
//!
//! `aether-public-wallet::payment` owns the code — the five provider callbacks,
//! the generic HMAC callback and the credit path — and `support.rs` imports its
//! entry point from there. The three re-export lines this file used to hold (the
//! dispatcher, plus an empty `payment_epay` module that nothing had read since
//! `billing.rs` stopped composing EPay checkout through it) are gone.
//!
//! The tests stay because they construct an `AppState` and drive the wallet host
//! impl: `handle_payment_callback_with_wallet_repository` takes the host, and the
//! only host in the tree is this binary's.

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
