//! Wallet scenarios migrated out of the gateway crate's private
//! `public_support::wallet` module: redeem codes, balance, today cost and
//! wallet read routes.

use aether_integration_tests::support::public_support_support::crud as crud_support;
use std::sync::Arc;

use aether_data_contracts::repository::wallet::WalletWriteRepository;
use aether_data_memory::usage::InMemoryUsageReadRepository;
use aether_data_memory::wallet::InMemoryWalletRepository;
use aether_gateway::{build_router_with_state, AppState};
use aether_gateway_fixtures::build_test_auth_token;
use axum::http::StatusCode;
use chrono::Utc;
use serde_json::json;

use aether_integration_tests::support::frontdoor_support::*;
use aether_integration_tests::support::public_support_support::*;
use crud_support::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_redeems_wallet_code_locally() {
    ensure_test_jwt_secret();
    let now = Utc::now();
    let user = sample_auth_user(now);
    let access_token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".to_string(), json!(user.id.clone())),
            ("role".to_string(), json!(user.role.clone())),
            (
                "created_at".to_string(),
                json!(user.created_at.map(|value| value.to_rfc3339())),
            ),
            ("session_id".to_string(), json!("session-wallet-redeem-1")),
        ]),
        now + chrono::Duration::hours(1),
    );

    let wallet_repository = Arc::new(InMemoryWalletRepository::seed(vec![sample_auth_wallet(
        "user-auth-1",
        now,
    )]));
    let batch = wallet_repository
        .create_admin_redeem_code_batch(
            aether_data_contracts::repository::wallet::CreateAdminRedeemCodeBatchInput {
                name: "测试兑换".to_string(),
                amount_usd: 6.5,
                currency: "USD".to_string(),
                balance_bucket: "gift".to_string(),
                total_count: 1,
                expires_at: None,
                description: Some("public support".to_string()),
                created_by: Some("admin-user-1".to_string()),
            },
        )
        .await
        .expect("batch should create");
    let redeem_code = batch.codes[0].code.clone();

    let user_repository = user_repository_with_sessions(
        user,
        [sample_auth_session(
            "user-auth-1",
            "session-wallet-redeem-1",
            "device-wallet-redeem-1",
            "refresh-token-wallet-redeem-1",
            now,
        )],
    );
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(
            aether_gateway_data::GatewayDataState::with_user_and_wallet_for_tests(
                user_repository,
                wallet_repository,
            ),
        );
    let gateway = build_router_with_state(state);
    let (gateway_url, _gateway) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/api/wallet/redeem"))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-redeem-1")
        .header("user-agent", "AetherTest/1.0")
        .json(&json!({ "code": redeem_code }))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["batch_name"], "测试兑换");
    assert_eq!(payload["amount_usd"], 6.5);
    assert_eq!(payload["order"]["payment_method"], "gift_code");
    assert_eq!(payload["order"]["refundable_amount_usd"], 0.0);
    assert_eq!(payload["wallet"]["total_recharged"], 26.5);
    assert_eq!(payload["wallet"]["recharge_balance"], 12.5);
    assert_eq!(payload["wallet"]["gift_balance"], 9.5);
    assert_eq!(payload["wallet"]["refundable_balance"], 12.5);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_wallet_read_routes_locally_without_proxying_upstream() {
    ensure_test_jwt_secret();
    let now = Utc::now();
    let user = sample_auth_user(now);
    let access_token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".to_string(), json!(user.id)),
            ("role".to_string(), json!(user.role)),
            (
                "created_at".to_string(),
                json!(user.created_at.map(|value| value.to_rfc3339())),
            ),
            ("session_id".to_string(), json!("session-wallet-read-1")),
        ]),
        now + chrono::Duration::hours(1),
    );
    let (gateway_url, upstream_hits, _gateway, _upstream) = start_auth_gateway_with_state(
        user,
        sample_auth_wallet("user-auth-1", now),
        [sample_auth_session(
            "user-auth-1",
            "session-wallet-read-1",
            "device-wallet-read-1",
            "refresh-token-placeholder",
            now,
        )],
    )
    .await;

    let client = reqwest::Client::new();

    let transactions_response = client
        .get(format!(
            "{gateway_url}/api/wallet/transactions?limit=20&offset=0"
        ))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-read-1")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(transactions_response.status(), StatusCode::OK);
    let transactions_payload: serde_json::Value = transactions_response
        .json()
        .await
        .expect("json body should parse");
    assert_eq!(transactions_payload["wallet"]["id"], "wallet-auth-1");
    assert_eq!(transactions_payload["total"], 0);
    assert_eq!(
        transactions_payload["items"].as_array().map(Vec::len),
        Some(0)
    );

    let flow_response = client
        .get(format!("{gateway_url}/api/wallet/flow?limit=20&offset=0"))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-read-1")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(flow_response.status(), StatusCode::OK);
    let flow_payload: serde_json::Value =
        flow_response.json().await.expect("json body should parse");
    assert_eq!(flow_payload["wallet"]["id"], "wallet-auth-1");
    assert_eq!(flow_payload["today_entry"]["timezone"], "Asia/Shanghai");
    assert_eq!(flow_payload["today_entry"]["is_today"], true);
    assert_eq!(flow_payload["total"], 0);
    assert_eq!(flow_payload["items"].as_array().map(Vec::len), Some(0));

    let refunds_response = client
        .get(format!(
            "{gateway_url}/api/wallet/refunds?limit=20&offset=0"
        ))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-read-1")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(refunds_response.status(), StatusCode::OK);
    let refunds_payload: serde_json::Value = refunds_response
        .json()
        .await
        .expect("json body should parse");
    assert_eq!(refunds_payload["wallet"]["id"], "wallet-auth-1");
    assert_eq!(refunds_payload["total"], 0);
    assert_eq!(refunds_payload["items"].as_array().map(Vec::len), Some(0));

    let refund_detail_response = client
        .get(format!("{gateway_url}/api/wallet/refunds/refund-1"))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-read-1")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(refund_detail_response.status(), StatusCode::NOT_FOUND);
    let refund_detail_payload: serde_json::Value = refund_detail_response
        .json()
        .await
        .expect("json body should parse");
    assert_eq!(refund_detail_payload["detail"], "Refund request not found");

    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_rejects_invalid_wallet_nested_detail_paths_as_local_not_found_without_hitting_upstream(
) {
    ensure_test_jwt_secret();
    let now = Utc::now();
    let user = sample_auth_user(now);
    let access_token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".to_string(), json!(user.id)),
            ("role".to_string(), json!(user.role)),
            (
                "created_at".to_string(),
                json!(user.created_at.map(|value| value.to_rfc3339())),
            ),
            (
                "session_id".to_string(),
                json!("session-wallet-invalid-detail-1"),
            ),
        ]),
        now + chrono::Duration::hours(1),
    );
    let (gateway_url, upstream_hits, _gateway, _upstream) = start_auth_gateway_with_state(
        user,
        sample_auth_wallet("user-auth-1", now),
        [sample_auth_session(
            "user-auth-1",
            "session-wallet-invalid-detail-1",
            "device-wallet-invalid-detail-1",
            "refresh-token-placeholder",
            now,
        )],
    )
    .await;

    let client = reqwest::Client::new();

    let recharge_response = client
        .get(format!("{gateway_url}/api/wallet/recharge/order-1/confirm"))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-invalid-detail-1")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");
    assert_local_route_not_found_response(recharge_response).await;

    let refund_response = client
        .get(format!("{gateway_url}/api/wallet/refunds/refund-1/status"))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-invalid-detail-1")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");
    assert_local_route_not_found_response(refund_response).await;

    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_wallet_balance_locally_without_proxying_upstream() {
    ensure_test_jwt_secret();
    let now = Utc::now();
    let user = sample_auth_user(now);
    let access_token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".to_string(), json!(user.id)),
            ("role".to_string(), json!(user.role)),
            (
                "created_at".to_string(),
                json!(user.created_at.map(|value| value.to_rfc3339())),
            ),
            ("session_id".to_string(), json!("session-wallet-balance-1")),
        ]),
        now + chrono::Duration::hours(1),
    );
    let (gateway_url, upstream_hits, _gateway, _upstream) = start_auth_gateway_with_state(
        user,
        sample_auth_wallet("user-auth-1", now),
        [sample_auth_session(
            "user-auth-1",
            "session-wallet-balance-1",
            "device-wallet-balance-1",
            "refresh-token-placeholder",
            now,
        )],
    )
    .await;

    let response = reqwest::Client::new()
        .get(format!("{gateway_url}/api/wallet/balance"))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-balance-1")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["balance"], 15.5);
    assert_eq!(payload["recharge_balance"], 12.5);
    assert_eq!(payload["gift_balance"], 3.0);
    assert_eq!(payload["refundable_balance"], 12.5);
    assert_eq!(payload["currency"], "USD");
    assert_eq!(payload["limit_mode"], "finite");
    assert_eq!(payload["unlimited"], false);
    assert_eq!(payload["pending_refund_count"], 0);
    assert_eq!(payload["wallet"]["id"], "wallet-auth-1");
    assert_eq!(payload["wallet"]["status"], "active");
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_wallet_today_cost_locally_without_proxying_upstream() {
    ensure_test_jwt_secret();
    let auth_now = Utc::now();
    let usage_now = wallet_today_usage_test_time();
    let user = sample_auth_user(auth_now);
    let access_token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".to_string(), json!(user.id)),
            ("role".to_string(), json!(user.role)),
            (
                "created_at".to_string(),
                json!(user.created_at.map(|value| value.to_rfc3339())),
            ),
            ("session_id".to_string(), json!("session-wallet-today-1")),
        ]),
        auth_now + chrono::Duration::hours(1),
    );
    let usage_repository = Arc::new(InMemoryUsageReadRepository::seed(vec![
        sample_user_usage_audit(
            "usage-wallet-today-1",
            "req-wallet-today-1",
            "user-auth-1",
            "gpt-4.1",
            "OpenAI",
            "completed",
            usage_now - chrono::Duration::minutes(30),
        ),
        sample_user_usage_audit(
            "usage-wallet-old-1",
            "req-wallet-old-1",
            "user-auth-1",
            "gpt-4.1",
            "OpenAI",
            "completed",
            usage_now - chrono::Duration::days(1),
        ),
    ]));
    let (gateway_url, upstream_hits, _gateway, _upstream) = start_auth_gateway_with_usage_state(
        user,
        sample_auth_wallet("user-auth-1", auth_now),
        [sample_auth_session(
            "user-auth-1",
            "session-wallet-today-1",
            "device-wallet-today-1",
            "refresh-token-placeholder",
            auth_now,
        )],
        usage_repository,
    )
    .await;

    let response = reqwest::Client::new()
        .get(format!("{gateway_url}/api/wallet/today-cost"))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-today-1")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["is_today"], true);
    assert_eq!(payload["total_requests"], 1);
    assert_eq!(payload["input_tokens"], 120);
    assert_eq!(payload["cache_read_tokens"], 15);
    assert_eq!(payload["total_cost"], 1.25);
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_wallet_flow_today_entry_uses_live_settled_usage() {
    ensure_test_jwt_secret();
    let auth_now = Utc::now();
    let usage_now = wallet_today_usage_test_time();
    let user = sample_auth_user(auth_now);
    let access_token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".to_string(), json!(user.id)),
            ("role".to_string(), json!(user.role)),
            (
                "created_at".to_string(),
                json!(user.created_at.map(|value| value.to_rfc3339())),
            ),
            ("session_id".to_string(), json!("session-wallet-flow-today")),
        ]),
        auth_now + chrono::Duration::hours(1),
    );
    let usage_repository = Arc::new(InMemoryUsageReadRepository::seed(vec![
        sample_user_usage_audit(
            "usage-wallet-flow-today",
            "req-wallet-flow-today",
            "user-auth-1",
            "gpt-4.1",
            "OpenAI",
            "completed",
            usage_now,
        ),
    ]));
    let (gateway_url, upstream_hits, _gateway, _upstream) = start_auth_gateway_with_usage_state(
        user,
        sample_auth_wallet("user-auth-1", auth_now),
        [sample_auth_session(
            "user-auth-1",
            "session-wallet-flow-today",
            "device-wallet-flow-today",
            "refresh-token-placeholder",
            auth_now,
        )],
        usage_repository,
    )
    .await;

    let response = reqwest::Client::new()
        .get(format!("{gateway_url}/api/wallet/flow?limit=20&offset=0"))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-flow-today")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["today_entry"]["is_today"], true);
    assert_eq!(payload["today_entry"]["timezone"], "Asia/Shanghai");
    assert_eq!(payload["today_entry"]["total_requests"], 1);
    assert_eq!(payload["today_entry"]["input_tokens"], 120);
    assert_eq!(payload["today_entry"]["cache_read_tokens"], 15);
    assert_eq!(payload["today_entry"]["total_cost"], 1.25);
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_returns_service_unavailable_for_wallet_today_cost_without_usage_reader() {
    ensure_test_jwt_secret();
    let now = Utc::now();
    let user = sample_auth_user(now);
    let access_token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".to_string(), json!(user.id)),
            ("role".to_string(), json!(user.role)),
            (
                "created_at".to_string(),
                json!(user.created_at.map(|value| value.to_rfc3339())),
            ),
            (
                "session_id".to_string(),
                json!("session-wallet-today-unavailable"),
            ),
        ]),
        now + chrono::Duration::hours(1),
    );
    let (gateway_url, upstream_hits, _gateway, _upstream) = start_auth_gateway_with_state(
        user,
        sample_auth_wallet("user-auth-1", now),
        [sample_auth_session(
            "user-auth-1",
            "session-wallet-today-unavailable",
            "device-wallet-today-unavailable",
            "refresh-token-placeholder",
            now,
        )],
    )
    .await;

    let response = reqwest::Client::new()
        .get(format!("{gateway_url}/api/wallet/today-cost"))
        .header("authorization", format!("Bearer {access_token}"))
        .header("x-client-device-id", "device-wallet-today-unavailable")
        .header("user-agent", "AetherTest/1.0")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["detail"], "服务暂不可用，请稍后重试");
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);
}
