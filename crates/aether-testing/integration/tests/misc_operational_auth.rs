//! Operational-auth scenarios migrated out of the gateway crate's
//! `tests/operational_auth.rs`.
//!
//! The app's suite issued tokens against its `#[cfg(test)]` auth stores; here
//! the same user/session/management-token records are seeded into the data
//! layer and authenticated through the production gate. Status codes,
//! `cache-control` / `www-authenticate` headers, error payloads and the
//! required-permission body are preserved.

use aether_gateway::build_router_with_state;
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use http::header::{AUTHORIZATION, CACHE_CONTROL};

use aether_integration_tests::support::misc_support::{
    issue_operational_session, management_token, state_with_management_tokens,
    state_with_management_tokens_for_role, state_with_operational_session,
    state_with_operational_session_user, OPERATIONAL_ADMIN_DEVICE_ID,
};

/// Spawn the real router on a loopback port.
async fn spawn_gateway(state: aether_gateway::AppState) -> SpawnedServer {
    SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start")
}

#[tokio::test]
async fn operational_session_requires_matching_device_id() {
    let fixture = issue_operational_session(OPERATIONAL_ADMIN_DEVICE_ID, "admin");
    let state = state_with_operational_session(GatewayDataState::disabled(), &fixture);
    let gateway = spawn_gateway(state).await;

    let response = reqwest::Client::new()
        .get(format!("{}/_gateway/metrics", gateway.base_url()))
        .bearer_auth(&fixture.access_token)
        .header("x-client-device-id", "different-device")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), http::StatusCode::UNAUTHORIZED);
    assert_eq!(
        response
            .headers()
            .get(CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
}

#[tokio::test]
async fn operational_session_rejects_a_stale_user_security_version() {
    let fixture = issue_operational_session(OPERATIONAL_ADMIN_DEVICE_ID, "admin");
    let user = fixture
        .user
        .clone()
        .with_security_version(1)
        .expect("admin security version should update");
    let state = state_with_operational_session_user(GatewayDataState::disabled(), &fixture, user);
    let gateway = spawn_gateway(state).await;

    let response = reqwest::Client::new()
        .get(format!("{}/_gateway/metrics", gateway.base_url()))
        .bearer_auth(&fixture.access_token)
        .header("x-client-device-id", OPERATIONAL_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), http::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn operational_session_rejects_a_replaced_user_identity() {
    let fixture = issue_operational_session(OPERATIONAL_ADMIN_DEVICE_ID, "admin");
    let mut user = fixture.user.clone();
    user.created_at = user
        .created_at
        .map(|created_at| created_at + chrono::Duration::days(1));
    let state = state_with_operational_session_user(GatewayDataState::disabled(), &fixture, user);
    let gateway = spawn_gateway(state).await;

    let response = reqwest::Client::new()
        .get(format!("{}/_gateway/metrics", gateway.base_url()))
        .bearer_auth(&fixture.access_token)
        .header("x-client-device-id", OPERATIONAL_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), http::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn operational_routes_reject_duplicate_authorization_headers() {
    let raw_token = "ae-operational-duplicate-authorization";
    let state = state_with_management_tokens(vec![(
        raw_token,
        management_token(
            "operational-duplicate-authorization",
            "placeholder-user",
            &["admin:monitoring:read"],
        ),
    )])
    .await;
    let gateway = spawn_gateway(state).await;

    // `reqwest` appends repeated headers, so the gateway sees the same two
    // `authorization` values the app's in-process request used to carry.
    let response = reqwest::Client::new()
        .get(format!("{}/_gateway/metrics", gateway.base_url()))
        .header(AUTHORIZATION, format!("Bearer {raw_token}"))
        .header(AUTHORIZATION, "Bearer ae-attacker-selected-token")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), http::StatusCode::UNAUTHORIZED);
    assert_eq!(
        response
            .headers()
            .get(CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
}

#[tokio::test]
async fn monitoring_read_management_token_cannot_read_request_candidate_traces() {
    let raw_token = "ae-operational-candidate-monitoring-read";
    let state = state_with_management_tokens(vec![(
        raw_token,
        management_token(
            "operational-candidate-monitoring-read",
            "placeholder-user",
            &["admin:monitoring:read"],
        ),
    )])
    .await;
    let gateway = spawn_gateway(state).await;
    let client = reqwest::Client::new();

    for path in [
        "/_gateway/audit/request-candidates/not-found",
        "/_gateway/audit/decision-trace/not-found",
    ] {
        let response = client
            .get(format!("{}{path}", gateway.base_url()))
            .bearer_auth(raw_token)
            .send()
            .await
            .expect("candidate trace request should succeed");

        assert_eq!(
            response.status(),
            http::StatusCode::FORBIDDEN,
            "path: {path}"
        );
        let payload: serde_json::Value = response.json().await.expect("response should parse");
        assert_eq!(
            payload["required_permission"], "admin:monitoring:admin",
            "path: {path}"
        );
    }
}

#[tokio::test]
async fn monitoring_admin_management_token_may_reach_request_candidate_trace_handlers() {
    let raw_token = "ae-operational-candidate-monitoring-admin";
    let state = state_with_management_tokens(vec![(
        raw_token,
        management_token(
            "operational-candidate-monitoring-admin",
            "placeholder-user",
            &["admin:monitoring:admin"],
        ),
    )])
    .await;
    let gateway = spawn_gateway(state).await;
    let client = reqwest::Client::new();

    for path in [
        "/_gateway/audit/request-candidates/not-found",
        "/_gateway/audit/decision-trace/not-found",
    ] {
        let response = client
            .get(format!("{}{path}", gateway.base_url()))
            .bearer_auth(raw_token)
            .send()
            .await
            .expect("candidate trace request should succeed");

        assert_eq!(
            response.status(),
            http::StatusCode::NOT_FOUND,
            "path: {path}"
        );
    }
}

#[tokio::test]
async fn usage_management_token_cannot_read_audit_bundle_candidate_trace() {
    let raw_token = "ae-operational-usage-read";
    let state = state_with_management_tokens(vec![(
        raw_token,
        management_token(
            "operational-usage-read",
            "placeholder-user",
            &["admin:usage:read"],
        ),
    )])
    .await;
    let gateway = spawn_gateway(state).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{}/_gateway/audit/request-audit/not-found",
            gateway.base_url()
        ))
        .bearer_auth(raw_token)
        .send()
        .await
        .expect("audit bundle request should succeed");

    assert_eq!(response.status(), http::StatusCode::FORBIDDEN);
    let payload: serde_json::Value = response.json().await.expect("response should parse");
    assert_eq!(payload["required_permission"], "admin:monitoring:admin");
}

#[tokio::test]
async fn usage_and_api_key_management_token_cannot_read_audit_bundle_candidate_trace() {
    let raw_token = "ae-operational-audit-bundle-read";
    let state = state_with_management_tokens(vec![(
        raw_token,
        management_token(
            "operational-audit-bundle-read",
            "placeholder-user",
            &["admin:usage:read", "admin:api_keys:read"],
        ),
    )])
    .await;
    let gateway = spawn_gateway(state).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{}/_gateway/audit/request-audit/not-found",
            gateway.base_url()
        ))
        .bearer_auth(raw_token)
        .send()
        .await
        .expect("audit bundle request should succeed");

    assert_eq!(response.status(), http::StatusCode::FORBIDDEN);
    let payload: serde_json::Value = response.json().await.expect("response should parse");
    assert_eq!(payload["required_permission"], "admin:monitoring:admin");
}

#[tokio::test]
async fn three_permission_management_token_may_reach_audit_bundle_handler() {
    let raw_token = "ae-operational-audit-bundle-full-read";
    let state = state_with_management_tokens(vec![(
        raw_token,
        management_token(
            "operational-audit-bundle-full-read",
            "placeholder-user",
            &[
                "admin:monitoring:admin",
                "admin:usage:read",
                "admin:api_keys:read",
            ],
        ),
    )])
    .await;
    let gateway = spawn_gateway(state).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{}/_gateway/audit/request-audit/not-found",
            gateway.base_url()
        ))
        .bearer_auth(raw_token)
        .send()
        .await
        .expect("audit bundle request should succeed");

    assert_eq!(response.status(), http::StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn downgraded_audit_admin_management_token_cannot_read_full_admin_audit_routes() {
    let raw_token = "ae-operational-downgraded-audit-admin";
    let state = state_with_management_tokens_for_role(
        vec![(
            raw_token,
            management_token(
                "operational-downgraded-audit-admin",
                "placeholder-user",
                &[
                    "admin:monitoring:admin",
                    "admin:usage:read",
                    "admin:api_keys:read",
                ],
            ),
        )],
        "audit_admin",
    )
    .await;
    let gateway = spawn_gateway(state).await;
    let client = reqwest::Client::new();

    for path in [
        "/_gateway/audit/request-candidates/not-found",
        "/_gateway/audit/decision-trace/not-found",
        "/_gateway/audit/request-audit/not-found",
    ] {
        let response = client
            .get(format!("{}{path}", gateway.base_url()))
            .bearer_auth(raw_token)
            .send()
            .await
            .expect("full-admin audit request should complete");

        assert_eq!(
            response.status(),
            http::StatusCode::FORBIDDEN,
            "path: {path}"
        );
        let payload: serde_json::Value = response.json().await.expect("response should parse");
        assert_eq!(
            payload["required_permission"], "admin:monitoring:admin",
            "path: {path}"
        );
    }
}

#[tokio::test]
async fn audit_admin_session_cannot_read_candidate_audit_routes() {
    let fixture = issue_operational_session(OPERATIONAL_ADMIN_DEVICE_ID, "audit_admin");
    let state = state_with_operational_session(GatewayDataState::disabled(), &fixture);
    let gateway = spawn_gateway(state).await;
    let client = reqwest::Client::new();

    let usage = client
        .get(format!(
            "{}/_gateway/audit/request-usage/not-found",
            gateway.base_url()
        ))
        .bearer_auth(&fixture.access_token)
        .header("x-client-device-id", OPERATIONAL_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("usage audit request should succeed");
    assert_eq!(usage.status(), http::StatusCode::NOT_FOUND);

    for path in [
        "/_gateway/audit/request-candidates/not-found",
        "/_gateway/audit/decision-trace/not-found",
        "/_gateway/audit/request-audit/not-found",
    ] {
        let response = client
            .get(format!("{}{path}", gateway.base_url()))
            .bearer_auth(&fixture.access_token)
            .header("x-client-device-id", OPERATIONAL_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("candidate audit request should succeed");

        assert_eq!(
            response.status(),
            http::StatusCode::FORBIDDEN,
            "path: {path}"
        );
        let payload: serde_json::Value = response.json().await.expect("response should parse");
        assert_eq!(
            payload["required_permission"], "admin:monitoring:admin",
            "path: {path}"
        );
    }
}

#[tokio::test]
async fn malformed_management_token_ip_rules_fail_closed() {
    let raw_token = "ae-operational-malformed-ip-rules";
    let mut stored = management_token(
        "operational-malformed-ip-rules",
        "placeholder-user",
        &["admin:monitoring:read"],
    );
    stored.token.allowed_ips = Some(serde_json::json!(["!not-an-ip"]));
    let state = state_with_management_tokens(vec![(raw_token, stored)]).await;
    let gateway = spawn_gateway(state).await;

    let response = reqwest::Client::new()
        .get(format!("{}/_gateway/metrics", gateway.base_url()))
        .bearer_auth(raw_token)
        .send()
        .await
        .expect("metrics request should succeed");

    assert_eq!(response.status(), http::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn json_null_management_token_permissions_fail_closed() {
    let raw_token = "ae-operational-json-null-permissions";
    let mut stored = management_token(
        "operational-json-null-permissions",
        "placeholder-user",
        &["admin:monitoring:read"],
    );
    stored.token.permissions = Some(serde_json::Value::Null);
    let state = state_with_management_tokens(vec![(raw_token, stored)]).await;
    let gateway = spawn_gateway(state).await;

    let response = reqwest::Client::new()
        .get(format!("{}/_gateway/metrics", gateway.base_url()))
        .bearer_auth(raw_token)
        .send()
        .await
        .expect("metrics request should complete");

    assert_eq!(response.status(), http::StatusCode::UNAUTHORIZED);
}
