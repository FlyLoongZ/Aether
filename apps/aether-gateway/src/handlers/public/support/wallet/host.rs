//! `impl PublicWalletHost for AppState`, and the family's `AppState` tests. The one
//! method exists because `BillingHost` and `PublicAuthHost` already have impls here.
//!
//! `maintenance_timezone` forwards to `crate::maintenance::maintenance_timezone`
//! (`APP_TIMEZONE`, parsed, falling back to `MAINTENANCE_DEFAULT_TIMEZONE`) rather
//! than letting the crate read the variable itself: the wallet's "today" window and
//! the maintenance worker's daily-usage aggregation have to agree on that zone, and a
//! second copy of the env read would decide a different day for a balance row.
//!
//! The tests below call `AppState::new()` for its key ring, and one of them for the
//! legacy-Fernet migration path; a crate cannot host them, since `AppState` is the
//! binary's.

use aether_public_wallet::PublicWalletHost;
use chrono_tz::Tz;

use crate::AppState;

impl PublicWalletHost for AppState {
    fn maintenance_timezone(&self) -> Tz {
        crate::maintenance::maintenance_timezone()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
    use aether_data_contracts::repository::wallet::{
        CreateWalletRechargeOrderInput, CreateWalletRechargeOrderOutcome, StoredAdminPaymentOrder,
        WalletReadRepository, WalletWriteRepository,
    };
    use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
    use aether_data_memory::wallet::InMemoryWalletRepository;
    use aether_public_wallet::wallet::{
        prepare_wallet_gateway_response_for_storage, sanitize_wallet_gateway_response,
        wallet_payment_instructions_from_checkout, wallet_payment_instructions_from_stored,
        wallet_recharge_order_is_settled, wallet_recharge_replay_payment_instructions,
        WALLET_RECHARGE_ORDER_KIND,
    };
    use aether_system_config::STRIPE_CLIENT_SECRET_ENCRYPTED_KEY;
    use chrono::Utc;
    use serde_json::json;

    use crate::handlers::shared::encrypt_catalog_secret_with_fallbacks;
    use crate::AppState;
    use aether_gateway_data::GatewayDataState;

    /// Fixtures spell instants as epoch seconds because that is how they read as
    /// data; the fields they build hold real instants.
    fn ts(secs: i64) -> chrono::DateTime<Utc> {
        chrono::DateTime::<Utc>::from_timestamp(secs, 0).expect("test timestamp should be in range")
    }

    fn stored_checkout_order(
        provider: &str,
        status: &str,
        expires_at: Option<chrono::DateTime<Utc>>,
        gateway_response: serde_json::Value,
    ) -> StoredAdminPaymentOrder {
        StoredAdminPaymentOrder {
            id: "order-test".to_string(),
            order_no: "po-test".to_string(),
            wallet_id: "wallet-test".to_string(),
            user_id: Some("user-test".to_string()),
            amount_usd: 10.0,
            pay_amount: Some(10.0),
            pay_currency: Some("USD".to_string()),
            exchange_rate: Some(1.0),
            refunded_amount_usd: 0.0,
            refundable_amount_usd: 0.0,
            payment_method: provider.to_string(),
            payment_provider: Some(provider.to_string()),
            order_kind: WALLET_RECHARGE_ORDER_KIND.to_string(),
            gateway_order_id: Some("gateway-test".to_string()),
            gateway_response: Some(gateway_response),
            status: status.to_string(),
            created_at: ts(1),
            paid_at: None,
            credited_at: None,
            expires_at,
        }
    }

    #[tokio::test]
    async fn stripe_client_secret_is_encrypted_at_rest_and_only_rehydrated_explicitly() {
        let state = AppState::new().expect("test app state");
        let client_secret = "pi_test_123_secret_payment_capability";
        let checkout = json!({
            "gateway": "stripe",
            "gateway_order_id": "pi_test_123",
            "intent_id": "pi_test_123",
            "client_secret": client_secret,
            "publishable_key": "pk_test_public",
            "payment_channel": "card",
        });

        let stored = prepare_wallet_gateway_response_for_storage(
            &state,
            "stripe",
            "po-test",
            "user-test",
            &checkout,
        )
        .expect("Stripe checkout should encrypt");
        assert!(stored.get("client_secret").is_none());
        assert!(stored
            .get(STRIPE_CLIENT_SECRET_ENCRYPTED_KEY)
            .and_then(serde_json::Value::as_str)
            .is_some());
        assert!(!stored.to_string().contains(client_secret));

        let projected = sanitize_wallet_gateway_response(Some(stored.clone()));
        assert!(projected.get("client_secret").is_none());
        assert!(projected.get(STRIPE_CLIENT_SECRET_ENCRYPTED_KEY).is_none());

        let fresh = wallet_payment_instructions_from_checkout("stripe", &checkout);
        assert_eq!(fresh["client_secret"], client_secret);
        let order = stored_checkout_order(
            "stripe",
            "pending",
            Some(chrono::DateTime::<chrono::Utc>::MAX_UTC),
            stored,
        );
        let resumed = wallet_payment_instructions_from_stored(&state, &order).await;
        assert_eq!(resumed["client_secret"], client_secret);
    }

    #[tokio::test]
    async fn wallet_stripe_client_secret_cannot_be_copied_to_another_order_or_kind() {
        let state = AppState::new().expect("test app state");
        let client_secret = "pi_wallet_source_secret_capability";
        let stored = prepare_wallet_gateway_response_for_storage(
            &state,
            "stripe",
            "po-source",
            "user-source",
            &json!({
                "gateway": "stripe",
                "client_secret": client_secret,
                "publishable_key": "pk_test_public",
            }),
        )
        .expect("source checkout should encrypt");
        let mut source = stored_checkout_order(
            "stripe",
            "pending",
            Some(chrono::DateTime::<chrono::Utc>::MAX_UTC),
            stored.clone(),
        );
        source.id = "order-source".to_string();
        source.order_no = "po-source".to_string();
        source.user_id = Some("user-source".to_string());
        assert_eq!(
            wallet_payment_instructions_from_stored(&state, &source).await["client_secret"],
            client_secret
        );

        let mut foreign_order = source.clone();
        foreign_order.id = "order-foreign".to_string();
        foreign_order.order_no = "po-foreign".to_string();
        assert!(
            wallet_payment_instructions_from_stored(&state, &foreign_order)
                .await
                .get("client_secret")
                .is_none()
        );

        let mut foreign_owner = source.clone();
        foreign_owner.id = "order-foreign-owner".to_string();
        foreign_owner.user_id = Some("user-foreign".to_string());
        assert!(
            wallet_payment_instructions_from_stored(&state, &foreign_owner)
                .await
                .get("client_secret")
                .is_none()
        );

        let mut foreign_kind = source;
        foreign_kind.id = "order-plan".to_string();
        foreign_kind.order_kind = "plan_purchase".to_string();
        assert!(
            wallet_payment_instructions_from_stored(&state, &foreign_kind)
                .await
                .get("client_secret")
                .is_none()
        );
    }

    #[tokio::test]
    async fn legacy_wallet_stripe_secret_is_atomically_migrated_but_unknown_envelope_is_not() {
        let wallet_repository = Arc::new(InMemoryWalletRepository::default());
        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::default());
        let state = AppState::new()
            .expect("test app state")
            .with_data_state_for_tests(
                GatewayDataState::with_auth_and_wallet_for_tests(
                    auth_repository,
                    Arc::clone(&wallet_repository),
                )
                .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY),
            );
        let plaintext = "pi_legacy_wallet_secret_capability";
        let legacy = encrypt_catalog_secret_with_fallbacks(&state, plaintext)
            .expect("legacy Fernet should encrypt");
        let expires_at = Utc::now() + chrono::Duration::seconds(600);
        let order = match wallet_repository
            .create_wallet_recharge_order(CreateWalletRechargeOrderInput {
                preferred_wallet_id: Some("wallet-legacy".to_string()),
                user_id: "user-legacy".to_string(),
                amount_usd: 10.0,
                pay_amount: Some(10.0),
                pay_currency: Some("USD".to_string()),
                exchange_rate: Some(1.0),
                payment_method: "stripe".to_string(),
                payment_provider: Some("stripe".to_string()),
                payment_channel: Some("card".to_string()),
                gateway_order_id: "pi-legacy".to_string(),
                gateway_response: json!({
                    "gateway": "stripe",
                    "publishable_key": "pk_test_public",
                    (STRIPE_CLIENT_SECRET_ENCRYPTED_KEY): legacy,
                }),
                order_no: "po-legacy".to_string(),
                expires_at,
            })
            .await
            .expect("legacy order creation should run")
        {
            CreateWalletRechargeOrderOutcome::Created(order) => order,
            other => panic!("unexpected legacy order outcome: {other:?}"),
        };

        let instructions = wallet_payment_instructions_from_stored(&state, &order).await;
        assert_eq!(instructions["client_secret"], plaintext);
        let migrated = wallet_repository
            .find_admin_payment_order(&order.id)
            .await
            .expect("migrated order should be readable")
            .expect("migrated order should remain");
        assert!(migrated
            .gateway_response
            .as_ref()
            .and_then(|response| response[STRIPE_CLIENT_SECRET_ENCRYPTED_KEY].as_str())
            .is_some_and(|value| value.starts_with("aether-secret:v1:")));

        let unknown = "aether-payment-order-stripe-client-secret-v3:unknown";
        let unknown_order = match wallet_repository
            .create_wallet_recharge_order(CreateWalletRechargeOrderInput {
                preferred_wallet_id: Some("wallet-unknown".to_string()),
                user_id: "user-unknown".to_string(),
                amount_usd: 10.0,
                pay_amount: Some(10.0),
                pay_currency: Some("USD".to_string()),
                exchange_rate: Some(1.0),
                payment_method: "stripe".to_string(),
                payment_provider: Some("stripe".to_string()),
                payment_channel: Some("card".to_string()),
                gateway_order_id: "pi-unknown".to_string(),
                gateway_response: json!({
                    "gateway": "stripe",
                    "publishable_key": "pk_test_public",
                    (STRIPE_CLIENT_SECRET_ENCRYPTED_KEY): unknown,
                }),
                order_no: "po-unknown".to_string(),
                expires_at,
            })
            .await
            .expect("unknown-envelope order creation should run")
        {
            CreateWalletRechargeOrderOutcome::Created(order) => order,
            other => panic!("unexpected unknown-envelope outcome: {other:?}"),
        };
        assert!(
            wallet_payment_instructions_from_stored(&state, &unknown_order)
                .await
                .get("client_secret")
                .is_none()
        );
        let unchanged = wallet_repository
            .find_admin_payment_order(&unknown_order.id)
            .await
            .expect("unknown-envelope order should be readable")
            .expect("unknown-envelope order should remain");
        assert_eq!(
            unchanged
                .gateway_response
                .as_ref()
                .and_then(|response| response[STRIPE_CLIENT_SECRET_ENCRYPTED_KEY].as_str()),
            Some(unknown)
        );
    }

    #[tokio::test]
    async fn stored_legacy_plaintext_client_secret_is_not_replayed() {
        let state = AppState::new().expect("test app state");
        let legacy = json!({
            "gateway": "stripe",
            "client_secret": "pi_legacy_secret_plaintext",
            "publishable_key": "pk_test_public",
        });

        let order = stored_checkout_order(
            "stripe",
            "pending",
            Some(chrono::DateTime::<chrono::Utc>::MAX_UTC),
            legacy,
        );
        let instructions = wallet_payment_instructions_from_stored(&state, &order).await;
        assert!(instructions.get("client_secret").is_none());
        assert_eq!(instructions["publishable_key"], "pk_test_public");
    }

    #[tokio::test]
    async fn stored_stripe_client_secret_is_only_rehydrated_for_live_pending_orders() {
        let state = AppState::new().expect("test app state");
        let checkout = json!({
            "gateway": "stripe",
            "client_secret": "pi_test_123_secret_payment_capability",
            "publishable_key": "pk_test_public",
        });
        let stored = prepare_wallet_gateway_response_for_storage(
            &state,
            "stripe",
            "po-test",
            "user-test",
            &checkout,
        )
        .expect("Stripe checkout should encrypt");

        for (status, expires_at) in [
            ("paid", Some(chrono::DateTime::<Utc>::MAX_UTC)),
            ("credited", Some(chrono::DateTime::<Utc>::MAX_UTC)),
            ("expired", Some(chrono::DateTime::<Utc>::MAX_UTC)),
            ("pending", Some(ts(0))),
            ("pending", None),
        ] {
            let order = stored_checkout_order("stripe", status, expires_at, stored.clone());
            let instructions = wallet_payment_instructions_from_stored(&state, &order).await;
            assert!(
                instructions.get("client_secret").is_none(),
                "secret was replayed for status={status}, expires_at={expires_at:?}",
            );
            assert_eq!(
                instructions,
                json!({}),
                "checkout capabilities were replayed for status={status}, expires_at={expires_at:?}"
            );
        }

        let live_order = stored_checkout_order(
            "stripe",
            "pending",
            Some(chrono::Utc::now() + chrono::Duration::seconds(60)),
            stored,
        );
        let live = wallet_payment_instructions_from_stored(&state, &live_order).await;
        assert_eq!(live["publishable_key"], "pk_test_public");
        assert_eq!(
            live["client_secret"],
            "pi_test_123_secret_payment_capability"
        );
    }

    #[tokio::test]
    async fn stored_non_stripe_payment_instructions_are_only_returned_for_live_pending_orders() {
        let state = AppState::new().expect("test app state");
        let checkout = json!({
            "gateway": "alipay",
            "payment_url": "https://pay.example.test/order",
            "payment_params": {
                "out_trade_no": "order-1",
                "sign": "signed-value",
            },
        });
        let now = chrono::Utc::now();

        let live_order = stored_checkout_order(
            "alipay",
            "pending",
            Some(now + chrono::Duration::seconds(60)),
            checkout.clone(),
        );
        let live = wallet_payment_instructions_from_stored(&state, &live_order).await;
        assert_eq!(live["payment_url"], checkout["payment_url"]);

        for (status, expires_at) in [
            ("paid", Some(now + chrono::Duration::seconds(60))),
            ("credited", Some(now + chrono::Duration::seconds(60))),
            ("pending", Some(now - chrono::Duration::seconds(1))),
            ("pending", None),
        ] {
            let order = stored_checkout_order("alipay", status, expires_at, checkout.clone());
            let instructions = wallet_payment_instructions_from_stored(&state, &order).await;
            assert_eq!(
                instructions,
                json!({}),
                "status={status} expires={expires_at:?}"
            );
        }
    }

    #[test]
    fn unexpected_client_secret_is_removed_for_non_stripe_storage() {
        let state = AppState::new().expect("test app state");
        let checkout = json!({
            "gateway": "alipay",
            "payment_url": "https://pay.example.test/order",
            "client_secret": "pi_injected_secret_should_not_survive",
            "provider_private_token": "should_not_survive",
            "payment_params": {
                "client_secret": "pi_nested_secret_should_not_survive",
                "order_no": "order-1",
                "out_trade_no": "order-1",
                "sign": "signed-value",
                "nested": {"authorization": "Bearer secret"},
                "array": ["secret"],
            },
        });

        let stored = prepare_wallet_gateway_response_for_storage(
            &state,
            "alipay",
            "po-test",
            "user-test",
            &checkout,
        )
        .expect("non-Stripe checkout should project");
        assert!(stored.get("client_secret").is_none());
        assert!(stored.get("provider_private_token").is_none());
        assert!(stored["payment_params"].get("client_secret").is_none());
        assert!(stored["payment_params"].get("nested").is_none());
        assert!(stored["payment_params"].get("array").is_none());
        assert_eq!(stored["payment_params"]["out_trade_no"], "order-1");
        assert_eq!(stored["payment_params"]["sign"], "signed-value");
        assert_eq!(stored["payment_url"], checkout["payment_url"]);
    }

    #[test]
    fn checkout_claim_metadata_is_persisted_but_never_exposed() {
        let state = AppState::new().expect("test app state");
        // `attach_wallet_recharge_claim_token` is the crate's one-line insert;
        // spelled here so the fixture keeps the same checkout shape.
        let checkout = json!({
            "gateway": "alipay",
            "payment_url": "https://pay.example.test/order",
            "payment_channel": "alipay",
            "checkout_claim_token": "wrc_test_claim",
        });

        let stored = prepare_wallet_gateway_response_for_storage(
            &state,
            "alipay",
            "po-test",
            "user-test",
            &checkout,
        )
        .expect("checkout claim should be persistable");
        assert_eq!(
            stored
                .get("checkout_claim_token")
                .and_then(serde_json::Value::as_str),
            Some("wrc_test_claim")
        );
        let public = sanitize_wallet_gateway_response(Some(stored));
        assert!(public.get("checkout_claim_token").is_none());
    }

    #[tokio::test]
    async fn idempotent_replay_hides_expired_non_stripe_checkout() {
        let state = AppState::new().expect("test app state");
        let order = StoredAdminPaymentOrder {
            id: "expired-replay-order".to_string(),
            order_no: "po_idem_expired".to_string(),
            wallet_id: "wallet-expired-replay".to_string(),
            user_id: Some("user-expired-replay".to_string()),
            amount_usd: 10.0,
            pay_amount: Some(72.5),
            pay_currency: Some("CNY".to_string()),
            exchange_rate: Some(7.25),
            refunded_amount_usd: 0.0,
            refundable_amount_usd: 0.0,
            payment_method: "alipay".to_string(),
            payment_provider: Some("alipay".to_string()),
            order_kind: WALLET_RECHARGE_ORDER_KIND.to_string(),
            gateway_order_id: Some("po_idem_expired".to_string()),
            gateway_response: Some(json!({
                "gateway": "alipay",
                "payment_url": "https://pay.example.test/expired",
                "payment_channel": "alipay",
            })),
            status: "pending".to_string(),
            created_at: ts(0),
            paid_at: None,
            credited_at: None,
            expires_at: Some(ts(0)),
        };

        assert_eq!(
            wallet_recharge_replay_payment_instructions(&state, &order).await,
            json!({}),
        );
    }

    #[tokio::test]
    async fn replay_instructions_are_withheld_after_checkout_race_credits_order() {
        let state = AppState::new().expect("test app state");
        let mut order = StoredAdminPaymentOrder {
            id: "credited-checkout-order".to_string(),
            order_no: "po_credited_checkout".to_string(),
            wallet_id: "wallet-1".to_string(),
            user_id: Some("user-1".to_string()),
            amount_usd: 10.0,
            pay_amount: Some(72.5),
            pay_currency: Some("CNY".to_string()),
            exchange_rate: Some(7.25),
            refunded_amount_usd: 0.0,
            refundable_amount_usd: 0.0,
            payment_method: "alipay".to_string(),
            payment_provider: Some("alipay".to_string()),
            order_kind: WALLET_RECHARGE_ORDER_KIND.to_string(),
            gateway_order_id: Some("gw-1".to_string()),
            gateway_response: Some(json!({
                "gateway": "alipay",
                "payment_channel": "alipay",
                "payment_url": "https://pay.example.test/gw-1"
            })),
            status: "credited".to_string(),
            created_at: ts(1_700_000_000),
            paid_at: Some(ts(1_700_000_010)),
            credited_at: Some(ts(1_700_000_010)),
            expires_at: Some(chrono::DateTime::<Utc>::MAX_UTC),
        };

        assert!(wallet_recharge_order_is_settled(&order));
        assert_eq!(
            wallet_recharge_replay_payment_instructions(&state, &order).await,
            json!({}),
        );

        order.status = "paid".to_string();
        assert!(wallet_recharge_order_is_settled(&order));
        order.status = "pending".to_string();
        assert!(!wallet_recharge_order_is_settled(&order));
        order.status = "failed".to_string();
        assert!(!wallet_recharge_order_is_settled(&order));
    }
}
