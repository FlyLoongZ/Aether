//! Migrated from the gateway crate's private `admin::wallets` scenarios.

use aether_integration_tests::support::control_admin_users_support::*;

use aether_data_contracts::repository::wallet::AdminWalletTransactionRecord;
use aether_gateway::build_router_with_state;

use std::sync::{Arc, Mutex};

use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::users::StoredUserAuthRecord;
use aether_data_contracts::repository::wallet::StoredWalletSnapshot;
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::wallet::InMemoryWalletRepository;
use axum::body::Body;
use axum::routing::any;
use axum::{extract::Request, Router};
use http::StatusCode;
use serde_json::json;

use aether_gateway::AppState;

fn sample_wallet_snapshot(
    wallet_id: &str,
    user_id: Option<&str>,
    api_key_id: Option<&str>,
    limit_mode: &str,
) -> StoredWalletSnapshot {
    StoredWalletSnapshot::new(
        wallet_id.to_string(),
        user_id.map(ToOwned::to_owned),
        api_key_id.map(ToOwned::to_owned),
        12.5,
        2.5,
        limit_mode.to_string(),
        "USD".to_string(),
        "active".to_string(),
        30.0,
        10.0,
        3.0,
        1.5,
        ts(1_710_000_000),
    )
    .expect("wallet should build")
}

fn sample_transaction_record(
    transaction_id: &str,
    wallet_id: &str,
    operator_id: Option<&str>,
) -> AdminWalletTransactionRecord {
    AdminWalletTransactionRecord {
        id: transaction_id.to_string(),
        wallet_id: wallet_id.to_string(),
        category: "recharge".to_string(),
        reason_code: "manual_credit".to_string(),
        amount: 8.0,
        balance_before: 15.0,
        balance_after: 23.0,
        recharge_balance_before: 12.5,
        recharge_balance_after: 20.5,
        gift_balance_before: 2.5,
        gift_balance_after: 2.5,
        link_type: Some("payment_order".to_string()),
        link_id: Some("order-123".to_string()),
        operator_id: operator_id.map(ToOwned::to_owned),
        description: Some("Admin manual credit".to_string()),
        created_at: ts(1_710_000_200),
    }
}

#[allow(clippy::too_many_arguments)]
#[tokio::test]
async fn gateway_handles_admin_wallets_list_locally_with_trusted_admin_principal() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/wallets",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/api/admin/wallets?status=active&limit=20&offset=1"
        ))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["items"], json!([]));
    assert_eq!(payload["total"], json!(0));
    assert_eq!(payload["limit"], json!(20));
    assert_eq!(payload["offset"], json!(1));
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[tokio::test]
async fn gateway_handles_admin_wallets_list_locally_with_bearer_admin_session() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/wallets",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let state = admin_state();
    let access_token = admin_access_token().to_string();
    let gateway = build_router_with_state(state);
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/api/admin/wallets?limit=200&offset=0"
        ))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["items"], json!([]));
    assert_eq!(payload["total"], json!(0));
    assert_eq!(payload["limit"], json!(200));
    assert_eq!(payload["offset"], json!(0));
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[tokio::test]
async fn gateway_handles_admin_wallets_ledger_locally_with_trusted_admin_principal() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/wallets/ledger",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/api/admin/wallets/ledger?owner_type=user&category=adjust&limit=5&offset=2"
        ))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["items"], json!([]));
    assert_eq!(payload["total"], json!(0));
    assert_eq!(payload["limit"], json!(5));
    assert_eq!(payload["offset"], json!(2));
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[tokio::test]
async fn gateway_handles_admin_wallets_detail_locally_with_trusted_admin_principal() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/wallets/wallet-user-123",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );

    let user = StoredUserAuthRecord::new(
        "user-123".to_string(),
        Some("alice@example.com".to_string()),
        true,
        "alice".to_string(),
        Some("hash".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        None,
        None,
    )
    .expect("user should build");
    let wallet_repository = Arc::new(InMemoryWalletRepository::seed(vec![
        sample_wallet_snapshot("wallet-user-123", Some("user-123"), None, "finite"),
    ]));
    let operator = StoredUserAuthRecord::new(
        "admin-user-operator".to_string(),
        Some("admin@example.com".to_string()),
        true,
        "admin-operator".to_string(),
        Some("hash".to_string()),
        "admin".to_string(),
        "local".to_string(),
        true,
        false,
        None,
        None,
    )
    .expect("operator should build");

    let user_repository = admin_user_repository_with([user, operator]);
    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_tests(
                aether_gateway_data::GatewayDataState::with_user_and_wallet_for_tests(
                    user_repository,
                    wallet_repository,
                ),
            )
            .with_admin_wallet_transactions_for_tests([
                {
                    let mut transaction = sample_transaction_record(
                        "tx-456",
                        "wallet-user-123",
                        Some("admin-user-operator"),
                    );
                    transaction.created_at = ts(1_710_000_300);
                    transaction.description = Some("Most recent credit".to_string());
                    transaction
                },
                sample_transaction_record("tx-123", "wallet-user-123", Some("admin-user-operator")),
            ]),
    );
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!("{gateway_url}/api/admin/wallets/wallet-user-123"))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["id"], json!("wallet-user-123"));
    assert_eq!(payload["user_id"], json!("user-123"));
    assert_eq!(payload["owner_type"], json!("user"));
    assert_eq!(payload["owner_name"], json!("alice"));
    assert_eq!(payload["balance"], json!(15.0));
    assert_eq!(payload["recharge_balance"], json!(12.5));
    assert_eq!(payload["gift_balance"], json!(2.5));
    assert_eq!(payload["refundable_balance"], json!(12.5));
    assert_eq!(payload["unlimited"], json!(false));
    assert_eq!(payload["pending_refund_count"], serde_json::Value::Null);
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[tokio::test]
async fn gateway_handles_admin_api_key_wallet_detail_locally_with_trusted_admin_principal() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/wallets/wallet-key-123",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        None,
        StoredAuthApiKeySnapshot::new(
            "user-standalone".to_string(),
            "standalone-owner".to_string(),
            Some("owner@example.com".to_string()),
            "user".to_string(),
            "local".to_string(),
            true,
            false,
            None,
            None,
            None,
            "key-123".to_string(),
            Some("Standalone Key".to_string()),
            true,
            false,
            true,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("auth snapshot should build"),
    )]));
    let wallet_repository = Arc::new(InMemoryWalletRepository::seed(vec![
        sample_wallet_snapshot("wallet-key-123", None, Some("key-123"), "unlimited"),
    ]));

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_tests(
                aether_gateway_data::GatewayDataState::with_auth_and_wallet_for_tests(
                    auth_repository,
                    wallet_repository,
                ),
            ),
    );
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!("{gateway_url}/api/admin/wallets/wallet-key-123"))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["id"], json!("wallet-key-123"));
    assert_eq!(payload["api_key_id"], json!("key-123"));
    assert_eq!(payload["owner_type"], json!("api_key"));
    assert_eq!(payload["owner_name"], json!("Standalone Key"));
    assert_eq!(payload["unlimited"], json!(true));
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[tokio::test]
async fn gateway_handles_admin_wallets_transactions_locally_with_trusted_admin_principal() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/wallets/wallet-user-123/transactions",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );

    let user = StoredUserAuthRecord::new(
        "user-123".to_string(),
        Some("alice@example.com".to_string()),
        true,
        "alice".to_string(),
        Some("hash".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        None,
        None,
    )
    .expect("user should build");
    let wallet_repository = Arc::new(
        InMemoryWalletRepository::seed(vec![sample_wallet_snapshot(
            "wallet-user-123",
            Some("user-123"),
            None,
            "finite",
        )])
        .with_admin_wallet_transactions_for_tests([
            {
                let mut transaction = sample_transaction_record(
                    "tx-456",
                    "wallet-user-123",
                    Some("admin-user-operator"),
                );
                transaction.created_at = ts(1_710_000_300);
                transaction.description = Some("Most recent credit".to_string());
                transaction
            },
            sample_transaction_record("tx-123", "wallet-user-123", Some("admin-user-operator")),
        ]),
    );
    let operator = StoredUserAuthRecord::new(
        "admin-user-operator".to_string(),
        Some("admin@example.com".to_string()),
        true,
        "admin-operator".to_string(),
        Some("hash".to_string()),
        "admin".to_string(),
        "local".to_string(),
        true,
        false,
        None,
        None,
    )
    .expect("operator should build");

    let user_repository = admin_user_repository_with([user, operator]);
    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_tests(
                aether_gateway_data::GatewayDataState::with_user_and_wallet_for_tests(
                    user_repository,
                    wallet_repository,
                ),
            ),
    );
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/api/admin/wallets/wallet-user-123/transactions?limit=20&offset=1"
        ))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["wallet"]["id"], json!("wallet-user-123"));
    assert_eq!(payload["wallet"]["owner_name"], json!("alice"));
    assert_eq!(payload["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(payload["items"][0]["id"], json!("tx-123"));
    assert_eq!(payload["items"][0]["wallet_id"], json!("wallet-user-123"));
    assert_eq!(payload["items"][0]["owner_type"], json!("user"));
    assert_eq!(payload["items"][0]["owner_name"], json!("alice"));
    assert_eq!(payload["items"][0]["category"], json!("recharge"));
    assert_eq!(payload["items"][0]["reason_code"], json!("manual_credit"));
    assert_eq!(
        payload["items"][0]["operator_id"],
        json!("admin-user-operator")
    );
    assert_eq!(
        payload["items"][0]["operator_name"],
        json!("admin-operator")
    );
    assert_eq!(
        payload["items"][0]["operator_email"],
        json!("admin@example.com")
    );
    assert_eq!(
        payload["items"][0]["description"],
        json!("Admin manual credit")
    );
    assert_eq!(payload["total"], json!(2));
    assert_eq!(payload["limit"], json!(20));
    assert_eq!(payload["offset"], json!(1));
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[tokio::test]
async fn gateway_returns_bad_request_for_admin_wallet_transactions_with_empty_wallet_id() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/wallets//transactions",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router_with_state(admin_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!("{gateway_url}/api/admin/wallets//transactions"))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["detail"], "wallet_id 无效");
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[tokio::test]
async fn gateway_handles_admin_wallets_adjust_locally_with_trusted_admin_principal() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/wallets/wallet-adjust-123/adjust",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let wallet_repository = Arc::new(InMemoryWalletRepository::seed([sample_wallet_snapshot(
        "wallet-adjust-123",
        Some("user-1"),
        None,
        "finite",
    )]));
    let gateway = build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_tests(
                aether_gateway_data::GatewayDataState::with_user_and_wallet_for_tests(
                    admin_user_repository(),
                    wallet_repository,
                ),
            ),
    );
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!(
            "{gateway_url}/api/admin/wallets/wallet-adjust-123/adjust"
        ))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .json(&json!({
            "amount_usd": 4.0,
            "balance_type": "recharge",
            "description": "管理员调账"
        }))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["wallet"]["id"], "wallet-adjust-123");
    assert_eq!(payload["wallet"]["balance"], json!(19.0));
    assert_eq!(payload["wallet"]["recharge_balance"], json!(16.5));
    assert_eq!(payload["wallet"]["total_adjusted"], json!(5.5));
    assert_eq!(payload["transaction"]["category"], "adjust");
    assert_eq!(payload["transaction"]["reason_code"], "adjust_admin");
    assert_eq!(payload["transaction"]["amount"], json!(4.0));
    assert_eq!(payload["transaction"]["balance_before"], json!(15.0));
    assert_eq!(payload["transaction"]["balance_after"], json!(19.0));
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[tokio::test]
async fn gateway_handles_admin_wallets_recharge_locally_with_trusted_admin_principal() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/wallets/wallet-recharge-123/recharge",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let wallet_repository = Arc::new(InMemoryWalletRepository::seed([sample_wallet_snapshot(
        "wallet-recharge-123",
        Some("user-1"),
        None,
        "finite",
    )]));
    let gateway = build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_tests(
                aether_gateway_data::GatewayDataState::with_user_and_wallet_for_tests(
                    admin_user_repository(),
                    wallet_repository,
                ),
            ),
    );
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!(
            "{gateway_url}/api/admin/wallets/wallet-recharge-123/recharge"
        ))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .json(&json!({
            "amount_usd": 8.0,
            "payment_method": "admin_manual",
            "description": "管理员充值"
        }))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["wallet"]["id"], "wallet-recharge-123");
    assert_eq!(payload["wallet"]["balance"], json!(23.0));
    assert_eq!(payload["wallet"]["recharge_balance"], json!(20.5));
    assert_eq!(payload["wallet"]["total_recharged"], json!(38.0));
    assert_eq!(payload["payment_order"]["amount_usd"], json!(8.0));
    assert_eq!(payload["payment_order"]["payment_method"], "admin_manual");
    assert_eq!(payload["payment_order"]["status"], "credited");
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}
