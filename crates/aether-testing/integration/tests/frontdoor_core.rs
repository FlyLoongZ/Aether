//! Front-door health and static-frontend scenarios migrated out of the gateway
//! crate. These assert the gateway answers its own public endpoints without
//! proxying to the fallback upstream.

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use aether_gateway::{attach_static_frontend, build_router_with_state, AppState};
use aether_testkit::SpawnedServer;
use axum::http::StatusCode;
use serde_json::json;

use aether_integration_tests::support::frontdoor_support::{
    assert_no_upstream_hits, start_unproxied_upstream,
};

/// Public readiness path served by the gateway itself.
const READYZ_PATH: &str = "/readyz";

async fn spawn_gateway() -> SpawnedServer {
    SpawnedServer::start(build_router_with_state(
        AppState::new().expect("gateway should build"),
    ))
    .await
    .expect("gateway should start")
}

#[tokio::test]
async fn gateway_exposes_readyz_without_proxying_upstream() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = spawn_gateway().await;

    let response = reqwest::Client::new()
        .get(format!("{}{READYZ_PATH}", gateway.base_url()))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload, json!({ "status": "ready" }));
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test]
async fn gateway_handles_public_health_without_proxying_upstream() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = spawn_gateway().await;

    let response = reqwest::Client::new()
        .get(format!("{}/health", gateway.base_url()))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload, json!({ "status": "healthy" }));
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test]
async fn gateway_handles_public_service_health_without_proxying_upstream() {
    let (_upstream, upstream_hits) = start_unproxied_upstream().await;
    let gateway = spawn_gateway().await;

    let response = reqwest::Client::new()
        .get(format!("{}/v1/health", gateway.base_url()))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload, json!({ "status": "ok" }));
    assert_no_upstream_hits(&upstream_hits);
}

#[tokio::test]
async fn gateway_serves_frontend_routes_and_assets_without_shadowing_public_api() {
    let unique_suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be monotonic enough for tests")
        .as_nanos();
    let static_dir =
        std::env::temp_dir().join(format!("aether-gateway-static-test-{unique_suffix}"));
    let assets_dir = static_dir.join("assets");
    fs::create_dir_all(&assets_dir).expect("static assets dir should be created");
    fs::write(
        static_dir.join("index.html"),
        "<!doctype html><html><body>Aether Frontend</body></html>",
    )
    .expect("index.html should be written");
    fs::write(assets_dir.join("app.js"), "console.log('frontend asset');")
        .expect("asset file should be written");

    let gateway = SpawnedServer::start(attach_static_frontend(
        build_router_with_state(AppState::new().expect("gateway should build")),
        &static_dir,
    ))
    .await
    .expect("gateway should start");
    let client = reqwest::Client::new();
    let gateway_url = gateway.base_url();

    let response = client
        .get(format!("{gateway_url}/"))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-store, no-cache, must-revalidate")
    );
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let body = response.text().await.expect("html body should be readable");
    assert!(content_type.starts_with("text/html"));
    assert!(body.contains("Aether Frontend"));

    let response = client
        .get(format!("{gateway_url}/guide"))
        .send()
        .await
        .expect("spa request should succeed");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-store, no-cache, must-revalidate")
    );
    let body = response.text().await.expect("spa body should be readable");
    assert!(body.contains("Aether Frontend"));

    let response = client
        .get(format!("{gateway_url}/assets/app.js"))
        .send()
        .await
        .expect("asset request should succeed");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .text()
            .await
            .expect("asset body should be readable"),
        "console.log('frontend asset');"
    );

    let response = client
        .get(format!("{gateway_url}/api/public/site-info"))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["site_name"], "Aether");
    assert_eq!(payload["site_subtitle"], "AI Gateway");

    let _ = fs::remove_dir_all(&static_dir);
}
