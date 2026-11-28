//! Admin endpoint rules-reveal scenarios migrated out of the gateway crate's
//! private `tests/control/admin/endpoints` module.
//!
//! The app suite resolved a public request context and called the local admin
//! handler directly, then read the `AdminAuditEvent` off the response
//! extensions. These scenarios drive the real admin route over HTTP with the
//! fixed administrator session seeded into the data layer, keeping the status,
//! header, JSON and redaction assertions. The audit event identity is not
//! observable over HTTP (the response finalizer removes the extension and
//! persists it through the process-global audit writer, which the testkit
//! surface cannot install); that is recorded as a testkit gap.

mod control_endpoints_support;

use std::sync::Arc;

use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_gateway::AppState;
use aether_gateway_data::GatewayDataState;
use http::StatusCode;
use serde_json::json;

use control_endpoints_support::*;

fn seeded_data() -> GatewayDataState {
    let mut endpoint = sample_endpoint(
        "endpoint-rules",
        "provider-rules",
        "openai:chat",
        "https://example.test",
    );
    endpoint.header_rules =
        Some(json!([{"action": "set", "key": "x-auth", "value": "request-secret"}]));
    endpoint.body_rules =
        Some(json!([{"action": "set", "path": "auth.token", "value": "body-secret"}]));
    endpoint.config = Some(json!({
        "private_token": "unrelated-secret",
        "response_header_rules": [{"action": "set", "key": "x-auth", "value": "response-secret"}]
    }));
    let repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![sample_provider("provider-rules", "custom", 10)],
        vec![endpoint],
        vec![],
    ));
    GatewayDataState::with_provider_catalog_reader_for_tests(repository)
}

fn seeded_state() -> AppState {
    admin_state().with_control_data_state(seeded_data())
}

#[tokio::test]
async fn endpoint_rules_reveal_is_scoped_audited_and_not_cached() {
    let gateway = build_router_with_state(seeded_state());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = admin_request(reqwest::Client::new().get(format!(
        "{gateway_url}/api/admin/endpoints/endpoint-rules/rules/reveal"
    )))
    .send()
    .await
    .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[http::header::CACHE_CONTROL],
        "no-store"
    );
    assert_eq!(response.headers()[http::header::PRAGMA], "no-cache");
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["header_rules"][0]["value"], "request-secret");
    assert_eq!(payload["body_rules"][0]["value"], "body-secret");
    assert_eq!(
        payload["response_header_rules"][0]["value"],
        "response-secret"
    );
    assert_eq!(payload.as_object().expect("object body").len(), 3);
    assert!(!payload.to_string().contains("unrelated-secret"));

    gateway_handle.abort();
}

#[tokio::test]
async fn endpoint_rules_reveal_denies_anonymous_and_non_admin_requests() {
    const NON_ADMIN_DEVICE_ID: &str = "device-non-admin-rules-reveal";
    let (non_admin_session, non_admin_token) =
        non_admin_session_and_token(NON_ADMIN_DEVICE_ID);
    let user_repository = control_user_repository_with_sessions(
        Vec::new(),
        vec![non_admin_session],
    );
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(
            seeded_data().with_user_reader(user_repository),
        );
    let gateway = build_router_with_state(state);
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let anonymous = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/api/admin/endpoints/endpoint-rules/rules/reveal"
        ))
        .send()
        .await
        .expect("anonymous request should complete");
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);
    let body = anonymous.text().await.expect("anonymous body should read");
    assert!(!body.contains("request-secret"));

    let non_admin = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/api/admin/endpoints/endpoint-rules/rules/reveal"
        ))
        .header(
            http::header::AUTHORIZATION,
            format!("Bearer {non_admin_token}"),
        )
        .header("x-client-device-id", NON_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("non-admin request should complete");
    assert_eq!(non_admin.status(), StatusCode::UNAUTHORIZED);
    let body = non_admin.text().await.expect("non-admin body should read");
    assert!(!body.contains("request-secret"));

    gateway_handle.abort();
}

#[tokio::test]
async fn endpoint_rules_reveal_returns_not_found_and_data_unavailable_without_fallback() {
    for (state, expected) in [
        (seeded_state(), StatusCode::NOT_FOUND),
        (admin_state(), StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let gateway = build_router_with_state(state);
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let response = admin_request(reqwest::Client::new().get(format!(
            "{gateway_url}/api/admin/endpoints/missing/rules/reveal"
        )))
        .send()
        .await
        .expect("request should succeed");
        assert_eq!(response.status(), expected);
        gateway_handle.abort();
    }
}
