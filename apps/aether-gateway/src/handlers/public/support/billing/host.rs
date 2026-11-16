//! `impl BillingSurfaceHost for AppState`, and the family's `AppState` test.
//!
//! `BillingSurfaceHost` is `PublicWalletHost` and nothing more: every `state.*` method
//! the family calls is already answered by a trait it inherits.
//!
//! The five plan reads and writes are not restated here. `AppState` spells each one as
//! `self.data.<x>(..).await.map_err(|err| GatewayError::Internal(err.to_string()))`, so
//! the crate's `state.data().<x>(..).await.map_err(data_layer_error)` reaches the same
//! repository with the same message. None of them has `cfg(test)` behaviour, unlike the
//! wallet reads: those come from in-memory stores in the app's test builds, and
//! `cfg(test)` is invisible across a crate boundary. The test here needs the app's own
//! key ring, so a crate cannot host it.

use aether_public_billing::BillingSurfaceHost;

use crate::AppState;

impl BillingSurfaceHost for AppState {}

#[cfg(test)]
mod tests {
    use aether_data_contracts::repository::wallet::StoredAdminPaymentOrder;
    use aether_public_wallet::wallet::{
        prepare_billing_gateway_response_for_storage, prepare_wallet_gateway_response_for_storage,
        wallet_payment_instructions_from_stored,
    };
    use chrono::Utc;
    use serde_json::json;

    use crate::AppState;

    /// Fixtures spell instants as epoch seconds because that is how they read as
    /// data; the fields they build hold real instants.
    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
            .expect("test timestamp should be in range")
    }

    fn pending_order(
        payment_method: &str,
        gateway_response: serde_json::Value,
    ) -> StoredAdminPaymentOrder {
        let now = Utc::now().timestamp().max(0) as u64;
        StoredAdminPaymentOrder {
            id: "order-test".to_string(),
            order_no: "pp-test".to_string(),
            wallet_id: "wallet-test".to_string(),
            user_id: Some("user-test".to_string()),
            amount_usd: 10.0,
            pay_amount: Some(72.5),
            pay_currency: Some("CNY".to_string()),
            exchange_rate: Some(7.25),
            refunded_amount_usd: 0.0,
            refundable_amount_usd: 0.0,
            payment_method: payment_method.to_string(),
            payment_provider: Some(
                gateway_response
                    .get("gateway")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(payment_method)
                    .to_string(),
            ),
            order_kind: "plan_purchase".to_string(),
            gateway_order_id: Some("gateway-test".to_string()),
            gateway_response: Some(gateway_response),
            status: "pending".to_string(),
            created_at: ts(now as i64),
            paid_at: None,
            credited_at: None,
            expires_at: Some(ts(now as i64 + 600)),
        }
    }

    #[tokio::test]
    async fn plan_stripe_client_secret_cannot_be_copied_to_another_order_or_wallet_kind() {
        let state = AppState::new().expect("test app state");
        let client_secret = "pi_plan_source_secret_capability";
        let stored = prepare_billing_gateway_response_for_storage(
            &state,
            "stripe",
            "pp-source",
            "user-source",
            &json!({
                "gateway": "stripe",
                "client_secret": client_secret,
                "publishable_key": "pk_test_public",
            }),
        )
        .expect("source plan checkout should encrypt");
        let mut source = pending_order("stripe", stored);
        source.id = "plan-order-source".to_string();
        source.order_no = "pp-source".to_string();
        source.user_id = Some("user-source".to_string());
        assert_eq!(
            wallet_payment_instructions_from_stored(&state, &source).await["client_secret"],
            client_secret
        );

        let mut foreign = source.clone();
        foreign.id = "plan-order-foreign".to_string();
        foreign.order_no = "pp-foreign".to_string();
        assert!(wallet_payment_instructions_from_stored(&state, &foreign)
            .await
            .get("client_secret")
            .is_none());

        let wallet_ciphertext = prepare_wallet_gateway_response_for_storage(
            &state,
            "stripe",
            "po-wallet-source",
            "user-source",
            &json!({
                "gateway": "stripe",
                "client_secret": "pi_wallet_source_secret_capability",
                "publishable_key": "pk_test_public",
            }),
        )
        .expect("wallet checkout should encrypt");
        let mut plan_with_wallet_ciphertext = pending_order("stripe", wallet_ciphertext);
        plan_with_wallet_ciphertext.id = "plan-with-wallet-ciphertext".to_string();
        plan_with_wallet_ciphertext.order_no = "po-wallet-source".to_string();
        plan_with_wallet_ciphertext.user_id = Some("user-source".to_string());
        assert!(
            wallet_payment_instructions_from_stored(&state, &plan_with_wallet_ciphertext)
                .await
                .get("client_secret")
                .is_none()
        );
    }
}
