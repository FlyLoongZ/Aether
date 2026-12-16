use super::InMemoryWalletRepository;
use aether_data_contracts::repository::wallet::{
    AdminWalletListQuery, CreatePlanPurchaseOrderInput, CreatePlanPurchaseOrderOutcome,
    StoredWalletSnapshot, WalletLookupKey, WalletReadRepository, WalletWriteRepository,
};
use aether_data_contracts::DataLayerError;
use chrono::{DateTime, Utc};
use serde_json::json;

/// Fixtures spell instants as epoch seconds because that is how they read as
/// data; the fields they build hold real instants.
fn ts(secs: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(secs, 0).expect("test timestamp should be in range")
}

fn sample_wallet() -> StoredWalletSnapshot {
    StoredWalletSnapshot::new(
        "wallet-1".to_string(),
        Some("user-1".to_string()),
        Some("key-1".to_string()),
        10.0,
        2.0,
        "finite".to_string(),
        "USD".to_string(),
        "active".to_string(),
        0.0,
        0.0,
        0.0,
        0.0,
        ts(100),
    )
    .expect("wallet should build")
}

#[tokio::test]
async fn compensation_delete_preserves_wallet_with_persisted_balance_in_memory() {
    let wallet = StoredWalletSnapshot::new(
        "funded-wallet".to_string(),
        Some("funded-user".to_string()),
        None,
        1.0,
        0.0,
        "finite".to_string(),
        "USD".to_string(),
        "active".to_string(),
        1.0,
        0.0,
        0.0,
        1.0,
        ts(100),
    )
    .expect("wallet should build");
    let repository = InMemoryWalletRepository::seed(vec![wallet]);

    assert!(!repository
        .delete_wallet_if_unreferenced("funded-wallet", WalletLookupKey::UserId("funded-user"))
        .await
        .expect("funded wallet must not be deleted"));
    assert!(repository
        .find(WalletLookupKey::UserId("funded-user"))
        .await
        .expect("wallet lookup should succeed")
        .is_some());
}
#[tokio::test]
async fn snapshot_compensation_deletes_matching_funded_wallet_and_preserves_changed_one() {
    let wallet = StoredWalletSnapshot::new(
        "import-funded-wallet".to_string(),
        Some("import-funded-user".to_string()),
        None,
        12.5,
        3.25,
        "finite".to_string(),
        "USD".to_string(),
        "active".to_string(),
        12.5,
        0.0,
        0.0,
        0.0,
        ts(4242),
    )
    .expect("wallet should build");
    let repository = InMemoryWalletRepository::seed(vec![wallet.clone()]);
    assert!(repository
        .delete_wallet_if_snapshot_matches_and_unreferenced(
            &wallet,
            WalletLookupKey::UserId("import-funded-user"),
        )
        .await
        .expect("matching snapshot should delete"));
    assert!(repository
        .find(WalletLookupKey::WalletId("import-funded-wallet"))
        .await
        .expect("wallet lookup should succeed")
        .is_none());

    let repository = InMemoryWalletRepository::seed(vec![wallet.clone()]);
    repository.with_wallets_mut(|wallets| {
        wallets
            .get_mut("import-funded-wallet")
            .expect("wallet should be seeded")
            .balance = 99.0;
    });
    assert!(!repository
        .delete_wallet_if_snapshot_matches_and_unreferenced(
            &wallet,
            WalletLookupKey::UserId("import-funded-user"),
        )
        .await
        .expect("changed snapshot should be retained"));
    assert!(repository
        .find(WalletLookupKey::WalletId("import-funded-wallet"))
        .await
        .expect("wallet lookup should succeed")
        .is_some());
}

#[tokio::test]
async fn snapshot_restore_is_compare_and_swap_in_memory() {
    let before = StoredWalletSnapshot::new(
        "existing-wallet".to_string(),
        Some("existing-user".to_string()),
        None,
        4.0,
        2.0,
        "finite".to_string(),
        "USD".to_string(),
        "active".to_string(),
        7.0,
        3.0,
        0.0,
        0.0,
        ts(100),
    )
    .expect("wallet should build");
    let mut after = before.clone();
    after.balance = 25.0;
    after.gift_balance = 5.0;
    after.total_recharged = 28.0;
    after.updated_at = ts(200);

    let repository = InMemoryWalletRepository::seed(vec![after.clone()]);
    assert!(repository
        .restore_wallet_if_snapshot_matches(
            &before,
            &after,
            WalletLookupKey::UserId("existing-user"),
        )
        .await
        .expect("matching post-state should restore"));
    assert_eq!(
        repository
            .find(WalletLookupKey::UserId("existing-user"))
            .await
            .expect("wallet lookup should succeed"),
        Some(before.clone())
    );

    let repository = InMemoryWalletRepository::seed(vec![after.clone()]);
    repository.with_wallets_mut(|wallets| {
        let wallet = wallets
            .get_mut("existing-wallet")
            .expect("wallet should be seeded");
        wallet.balance = 99.0;
        wallet.updated_at = ts(300);
    });
    assert!(!repository
        .restore_wallet_if_snapshot_matches(
            &before,
            &after,
            WalletLookupKey::UserId("existing-user"),
        )
        .await
        .expect("changed post-state should fail closed"));
    let retained = repository
        .find(WalletLookupKey::UserId("existing-user"))
        .await
        .expect("wallet lookup should succeed")
        .expect("changed wallet should remain");
    assert_eq!(retained.balance, 99.0);
    assert_eq!(retained.updated_at, ts(300));
}

#[tokio::test]
async fn updates_auth_wallet_limit_mode_and_snapshot_in_memory() {
    let repository = InMemoryWalletRepository::seed(vec![sample_wallet()]);

    let limit_updated = repository
        .update_auth_user_wallet_limit_mode("user-1", "unlimited")
        .await
        .expect("limit mode update should succeed")
        .expect("wallet should update");
    assert_eq!(limit_updated.limit_mode, "unlimited");

    let snapshot_updated = repository
        .update_auth_api_key_wallet_snapshot(
            "key-1",
            20.0,
            4.0,
            "finite",
            "USD",
            "active",
            30.0,
            5.0,
            1.0,
            2.0,
            Some(777),
        )
        .await
        .expect("snapshot update should succeed")
        .expect("wallet should update");
    assert_eq!(snapshot_updated.balance, 20.0);
    assert_eq!(snapshot_updated.gift_balance, 4.0);
    assert_eq!(snapshot_updated.total_recharged, 30.0);
    assert_eq!(snapshot_updated.total_consumed, 5.0);
    assert_eq!(snapshot_updated.total_refunded, 1.0);
    assert_eq!(snapshot_updated.total_adjusted, 2.0);
    assert_eq!(snapshot_updated.updated_at, ts(777));

    assert!(repository
        .update_auth_user_wallet_limit_mode("missing-user", "finite")
        .await
        .expect("missing limit mode update should succeed")
        .is_none());

    let user_wallet = repository
        .initialize_auth_user_wallet("user-2", 7.0, false)
        .await
        .expect("user wallet init should succeed")
        .expect("user wallet should initialize");
    assert_eq!(user_wallet.user_id.as_deref(), Some("user-2"));
    assert_eq!(user_wallet.gift_balance, 7.0);
    assert_eq!(user_wallet.total_adjusted, 7.0);

    let api_key_wallet = repository
        .initialize_auth_api_key_wallet("key-2", 7.0, true)
        .await
        .expect("api key wallet init should succeed")
        .expect("api key wallet should initialize");
    assert_eq!(api_key_wallet.api_key_id.as_deref(), Some("key-2"));
    assert_eq!(api_key_wallet.limit_mode, "unlimited");
    assert_eq!(api_key_wallet.gift_balance, 0.0);
}

#[tokio::test]
async fn finds_wallet_by_owner() {
    let repository = InMemoryWalletRepository::seed(vec![sample_wallet()]);
    let wallet = repository
        .find(WalletLookupKey::UserId("user-1"))
        .await
        .expect("lookup should succeed")
        .expect("wallet should exist");
    assert_eq!(wallet.id, "wallet-1");
}

#[tokio::test]
async fn lists_admin_wallets_with_filters_and_pagination() {
    let repository = InMemoryWalletRepository::seed(vec![
        sample_wallet(),
        StoredWalletSnapshot::new(
            "wallet-2".to_string(),
            Some("user-2".to_string()),
            None,
            3.0,
            1.0,
            "finite".to_string(),
            "USD".to_string(),
            "inactive".to_string(),
            0.0,
            0.0,
            0.0,
            0.0,
            ts(90),
        )
        .expect("wallet should build"),
        StoredWalletSnapshot::new(
            "wallet-3".to_string(),
            None,
            Some("key-3".to_string()),
            5.0,
            0.0,
            "unlimited".to_string(),
            "USD".to_string(),
            "active".to_string(),
            0.0,
            0.0,
            0.0,
            0.0,
            ts(110),
        )
        .expect("wallet should build"),
    ]);

    let page = repository
        .list_admin_wallets(&AdminWalletListQuery {
            user_id: None,
            status: Some("active".to_string()),
            owner_type: Some("api_key".to_string()),
            limit: 1,
            offset: 0,
        })
        .await
        .expect("list should succeed");

    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, "wallet-3");
    assert_eq!(page.items[0].updated_at, Some(ts(110)));

    let query = AdminWalletListQuery {
        user_id: Some("user-2".to_string()),
        owner_type: Some("user".to_string()),
        limit: 1,
        ..Default::default()
    };
    let selected = repository.list_admin_wallets(&query).await.unwrap();
    assert_eq!(selected.total, 1);
    assert_eq!(selected.items[0].id, "wallet-2");
    let missing = repository
        .list_admin_wallets(&AdminWalletListQuery {
            user_id: Some("missing-user".to_string()),
            ..query.clone()
        })
        .await
        .unwrap();
    assert_eq!(missing.total, 0);
    assert!(missing.items.is_empty());
    let beyond_page = repository
        .list_admin_wallets(&AdminWalletListQuery { offset: 1, ..query })
        .await
        .unwrap();
    assert_eq!(beyond_page.total, 1);
    assert!(beyond_page.items.is_empty());
}

#[tokio::test]
async fn daily_usage_queries_default_to_empty_in_memory() {
    let repository = InMemoryWalletRepository::seed(vec![sample_wallet()]);
    let today = repository
        .find_wallet_today_usage("wallet-1", "Asia/Shanghai")
        .await
        .expect("lookup should succeed");
    let history = repository
        .list_wallet_daily_usage_history("wallet-1", "Asia/Shanghai", 20)
        .await
        .expect("history should succeed");

    assert!(today.is_none());
    assert_eq!(history.total, 0);
    assert!(history.items.is_empty());
}

#[tokio::test]
async fn deletes_only_untouched_provisional_auth_wallets_in_memory() {
    let repository = InMemoryWalletRepository::seed(Vec::new());
    let provisional_wallet = repository
        .initialize_auth_user_wallet("provisional-user", 10.0, false)
        .await
        .expect("wallet initialization should succeed")
        .expect("provisional wallet should exist");

    assert!(repository
        .delete_provisional_auth_user_wallet(&provisional_wallet.id, "provisional-user")
        .await
        .expect("provisional cleanup should succeed"));
    assert!(repository
        .find(WalletLookupKey::UserId("provisional-user"))
        .await
        .expect("wallet lookup should succeed")
        .is_none());
}

#[tokio::test]
async fn provisional_cleanup_keeps_wallet_with_financial_activity_in_memory() {
    let wallet = StoredWalletSnapshot::new(
        "active-wallet".to_string(),
        Some("active-user".to_string()),
        None,
        0.0,
        10.0,
        "finite".to_string(),
        "USD".to_string(),
        "active".to_string(),
        0.0,
        1.0,
        0.0,
        10.0,
        ts(1),
    )
    .expect("wallet should build");
    let repository = InMemoryWalletRepository::seed([wallet]);

    assert!(!repository
        .delete_provisional_auth_user_wallet("active-wallet", "active-user")
        .await
        .expect("provisional cleanup should succeed"));
    assert!(repository
        .find(WalletLookupKey::UserId("active-user"))
        .await
        .expect("wallet lookup should succeed")
        .is_some());
}

#[tokio::test]
async fn lifetime_plan_purchase_blocks_duplicate_pending_order_in_memory() {
    let repository = InMemoryWalletRepository::seed(vec![sample_wallet()]);
    let snapshot = json!({
        "id": "first-plan",
        "duration_unit": "month",
        "duration_value": 1,
        "max_active_per_user": 1,
        "purchase_limit_scope": "lifetime",
        "entitlements": [
            {
                "type": "wallet_credit",
                "amount_usd": 1.0,
                "balance_bucket": "gift"
            }
        ]
    });

    let first = repository
        .create_plan_purchase_order(CreatePlanPurchaseOrderInput {
            preferred_wallet_id: None,
            user_id: "user-1".to_string(),
            amount_usd: 1.0,
            pay_amount: 7.2,
            pay_currency: "CNY".to_string(),
            exchange_rate: 7.2,
            payment_method: "alipay".to_string(),
            payment_provider: Some("epay".to_string()),
            payment_channel: Some("alipay".to_string()),
            gateway_order_id: "gateway-first-plan-1".to_string(),
            gateway_response: json!({ "checkout": true }),
            order_no: "order-first-plan-1".to_string(),
            product_id: "first-plan".to_string(),
            product_snapshot: snapshot.clone(),
            expires_at: ts(4_102_444_800),
        })
        .await
        .expect("first plan purchase should resolve");
    assert!(matches!(first, CreatePlanPurchaseOrderOutcome::Created(_)));

    let duplicate = repository
        .create_plan_purchase_order(CreatePlanPurchaseOrderInput {
            preferred_wallet_id: None,
            user_id: "user-1".to_string(),
            amount_usd: 1.0,
            pay_amount: 7.2,
            pay_currency: "CNY".to_string(),
            exchange_rate: 7.2,
            payment_method: "alipay".to_string(),
            payment_provider: Some("epay".to_string()),
            payment_channel: Some("alipay".to_string()),
            gateway_order_id: "gateway-first-plan-2".to_string(),
            gateway_response: json!({ "checkout": true }),
            order_no: "order-first-plan-2".to_string(),
            product_id: "first-plan".to_string(),
            product_snapshot: snapshot,
            expires_at: ts(4_102_444_800),
        })
        .await
        .expect("duplicate plan purchase should resolve");
    assert!(matches!(
        duplicate,
        CreatePlanPurchaseOrderOutcome::ActivePlanLimitReached
    ));

    let unlimited_snapshot = json!({
        "id": "unlimited-plan",
        "duration_unit": "month",
        "duration_value": 1,
        "max_active_per_user": 1,
        "purchase_limit_scope": "unlimited",
        "entitlements": [
            {
                "type": "wallet_credit",
                "amount_usd": 1.0,
                "balance_bucket": "gift"
            }
        ]
    });
    for index in 1..=2 {
        let order = repository
            .create_plan_purchase_order(CreatePlanPurchaseOrderInput {
                preferred_wallet_id: None,
                user_id: "user-1".to_string(),
                amount_usd: 1.0,
                pay_amount: 7.2,
                pay_currency: "CNY".to_string(),
                exchange_rate: 7.2,
                payment_method: "alipay".to_string(),
                payment_provider: Some("epay".to_string()),
                payment_channel: Some("alipay".to_string()),
                gateway_order_id: format!("gateway-unlimited-plan-{index}"),
                gateway_response: json!({ "checkout": true }),
                order_no: format!("order-unlimited-plan-{index}"),
                product_id: "unlimited-plan".to_string(),
                product_snapshot: unlimited_snapshot.clone(),
                expires_at: ts(4_102_444_800),
            })
            .await
            .expect("unlimited plan purchase should resolve");
        assert!(matches!(order, CreatePlanPurchaseOrderOutcome::Created(_)));
    }
}

#[tokio::test]
async fn plan_purchase_rejects_malformed_wallet_credit_in_memory() {
    let repository = InMemoryWalletRepository::seed(vec![sample_wallet()]);
    let result = repository
        .create_plan_purchase_order(CreatePlanPurchaseOrderInput {
            preferred_wallet_id: None,
            user_id: "user-1".to_string(),
            amount_usd: 1.0,
            pay_amount: 1.0,
            pay_currency: "USD".to_string(),
            exchange_rate: 1.0,
            payment_method: "stripe".to_string(),
            payment_provider: Some("stripe".to_string()),
            payment_channel: Some("card".to_string()),
            gateway_order_id: "gateway-invalid-wallet-credit".to_string(),
            gateway_response: json!({ "checkout": true }),
            order_no: "order-invalid-wallet-credit".to_string(),
            product_id: "invalid-wallet-credit-plan".to_string(),
            product_snapshot: json!({
                "id": "invalid-wallet-credit-plan",
                "purchase_limit_scope": "unlimited",
                "entitlements": [{
                    "type": "wallet_credit",
                    "amount_usd": 1.0,
                    "balance_bucket": "unknown"
                }]
            }),
            expires_at: ts(4_102_444_800),
        })
        .await;
    assert!(matches!(result, Err(DataLayerError::InvalidInput(_))));
    assert!(repository
        .payment_orders_by_id
        .read()
        .expect("wallet repo lock")
        .is_empty());
}
