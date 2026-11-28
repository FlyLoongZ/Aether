//! Admin provider-query request-validation scenarios migrated out of the gateway crate's private `tests/control/admin/provider_query` module.
//!
//! These drive the real gateway router over HTTP against testkit data states,
//! replacing the app's `cfg(test)` identity fallbacks with the fixed
//! administrator user/session seeded through the data layer.

mod control_provider_query_support;

use control_provider_query_support::*;

use std::sync::{Arc, Mutex};
use aether_contracts::ExecutionPlan;
use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus,
};
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogReadRepository, StoredProviderCatalogEndpoint,
};
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::global_models::InMemoryGlobalModelReadRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use axum::body::Body;
use axum::routing::any;
use axum::{extract::Request, Router};
use base64::Engine as _;
use http::StatusCode;
use serde_json::json;
use aether_gateway_data::GatewayDataState;


#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_rejects_admin_provider_query_invalid_json_body() {
    ensure_test_jwt_secret();
    gateway_rejects_admin_provider_query_invalid_json_body_impl().await
}

async fn gateway_rejects_admin_provider_query_invalid_json_body_impl() {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/api/admin/provider-query/models",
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
        .post(format!("{gateway_url}/api/admin/provider-query/models"))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body("{")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["detail"], json!("Invalid JSON request body"));
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}
