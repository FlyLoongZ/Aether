//! Fixtures shared by the migrated control admin endpoint/provider/
//! provider-query integration scenarios.
//!
//! The gateway's own `tests::control::admin` suites lived inside the app, so
//! they could call the local admin handlers directly and rely on the
//! `#[cfg(test)]` administrator identity. An integration build has neither: the
//! scenarios go through the real router with the real admin access-token path,
//! and the administrator user/session must be seeded into the user reader the
//! production auth gate resolves.
//!
//! This module keeps the adapters for that surface — `SpawnedServer`,
//! `build_router_with_state`, `with_data_state_for_testkit` — plus the app's
//! fixture helpers re-expressed on top of the public `testkit`/fixtures APIs.
//! It is intentionally separate from `control_support` (owned by the other
//! control migration batches) and only includes it to reuse the shared
//! administrator session fixtures.

#![allow(dead_code)] // every integration target links only part of this module
#![allow(unused_imports)] // each target links only the fixtures it needs

#[path = "../control_support/mod.rs"]
mod control_support;
pub use control_support::*;

use std::sync::{Arc, Mutex};

use aether_data_contracts::repository::global_models::{
    StoredAdminGlobalModel, StoredAdminProviderModel, StoredProviderActiveGlobalModel,
    StoredProviderModelStats, StoredPublicGlobalModel,
};
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogReadRepository, StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
    StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::quota::StoredProviderQuotaSnapshot;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
pub use aether_gateway::{build_router_with_state, AppState};
pub use aether_gateway_data::GatewayDataState;
use aether_system_config::ProviderCatalogCredentialField;
use aether_testkit::SpawnedServer;
use axum::body::{Body, Bytes};
use axum::routing::any;
use axum::{extract::Request, Router};
use chrono::{DateTime, Utc};
use http::StatusCode;
use serde_json::json;

pub use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY as DEV_ENCRYPTION_KEY;
pub use aether_gateway_fixtures::{
    encode_kiro_event_frame, encode_kiro_exception_frame, sample_request_candidate,
};

/// Detail every provider route returns when the catalog repository is absent.
pub const ADMIN_PROVIDERS_DATA_UNAVAILABLE_DETAIL: &str = "Admin provider catalog data unavailable";

/// Unix milliseconds to a `DateTime<Utc>` for fixtures that seed stored
/// timestamps.
pub fn ts_ms(ms: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_millis(ms).expect("valid test instant")
}

/// Credential-only gateway state for fixtures that seal or open a provider
/// secret.
pub fn credential_fixture_state() -> AppState {
    AppState::new()
        .expect("credential fixture state should build")
        .with_data_state_for_testkit(
            GatewayDataState::disabled().with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
        )
}

/// Open one provider catalog credential the way production reads it.
fn open_provider_catalog_credential(
    key: &StoredProviderCatalogKey,
    field: ProviderCatalogCredentialField,
) -> String {
    let stored = match field {
        ProviderCatalogCredentialField::ApiKey => key.encrypted_api_key.as_deref(),
        ProviderCatalogCredentialField::AuthConfig => key.encrypted_auth_config.as_deref(),
    }
    .expect("provider catalog credential should be present");
    aether_system_config::open_provider_catalog_credential(
        &FixtureKeyRing,
        &key.provider_id,
        &key.id,
        field,
        stored,
    )
    .expect("provider catalog credential should decrypt")
    .plaintext
}

/// Open the persisted API key of `key`.
pub fn open_provider_catalog_api_key(key: &StoredProviderCatalogKey) -> String {
    open_provider_catalog_credential(key, ProviderCatalogCredentialField::ApiKey)
}

/// Open the persisted auth config of `key`.
pub fn open_provider_catalog_auth_config(key: &StoredProviderCatalogKey) -> String {
    open_provider_catalog_credential(key, ProviderCatalogCredentialField::AuthConfig)
}

/// Open one credential by its app-suite field spelling (`api_key` /
/// `auth_config`).
pub fn open_provider_catalog_credential_for_test(
    key: &StoredProviderCatalogKey,
    field: &str,
) -> String {
    match field {
        "api_key" => open_provider_catalog_api_key(key),
        "auth_config" => open_provider_catalog_auth_config(key),
        _ => panic!("unsupported provider catalog credential field: {field}"),
    }
}

/// Build a provider catalog key using the same provider/key-bound v2 envelope
/// that production writes use.
pub fn sample_bound_key(
    id: &str,
    provider_id: &str,
    api_format: &str,
    secret: &str,
) -> StoredProviderCatalogKey {
    let mut key = aether_gateway_fixtures::sample_key(id, provider_id, api_format, secret);
    key.encrypted_api_key = Some(aether_gateway_fixtures::seal_catalog_api_key(
        provider_id,
        id,
        secret,
    ));
    key
}

/// Seal an auth-config fixture with the provider/key-bound v2 envelope.
pub fn sample_bound_auth_config(provider_id: &str, key_id: &str, plaintext: &str) -> String {
    aether_gateway_fixtures::seal_catalog_auth_config(provider_id, key_id, plaintext)
}

/// Seal an endpoint proxy password the way production stores it.
///
/// `aether_gateway::state::seal_endpoint_proxy_password_for_tests` is
/// `cfg(test)`-only. The purpose framing below is the production v2 binding the
/// reader validates; the key is the same development key every credential
/// fixture uses.
pub fn seal_endpoint_proxy_password_for_testkit(
    record_id: &str,
    plaintext: &str,
) -> Option<String> {
    let purpose = format!(
        "provider-catalog-proxy-credential-v2\0scope=endpoint\0field=password\0record-id-bytes={}\0{record_id}",
        record_id.len(),
    );
    aether_system_config::seal_runtime_secret_payload_with_encryption_key(
        Some(DEV_ENCRYPTION_KEY),
        &purpose,
        plaintext,
    )
}

/// Build the provider-scoped proxy representation used by the catalog reader.
pub fn sample_bound_provider_proxy(
    provider_id: &str,
    host: &str,
    password: &str,
) -> serde_json::Value {
    let purpose = format!(
        "provider-catalog-proxy-credential-v2\0scope=provider\0field=password\0record-id-bytes={}\0{provider_id}",
        provider_id.len(),
    );
    let sealed = aether_system_config::seal_runtime_secret_payload_with_encryption_key(
        Some(DEV_ENCRYPTION_KEY),
        &purpose,
        password,
    )
    .expect("provider proxy password should seal");
    json!({
        "host": host,
        "password": sealed,
    })
}

pub fn sample_provider_quota(provider_id: &str) -> StoredProviderQuotaSnapshot {
    StoredProviderQuotaSnapshot::new(
        provider_id.to_string(),
        "monthly_quota".to_string(),
        Some(100.0),
        12.5,
        Some(30),
        Some(ts(1_711_000_000)),
        Some(ts(1_711_000_000 + 30 * 24 * 60 * 60)),
        true,
    )
    .expect("provider quota should build")
}

pub fn sample_provider_model_stats(
    provider_id: &str,
    total_models: i64,
    active_models: i64,
) -> StoredProviderModelStats {
    StoredProviderModelStats::new(provider_id.to_string(), total_models, active_models)
        .expect("provider model stats should build")
}

pub fn sample_provider_active_global_model(
    provider_id: &str,
    global_model_id: &str,
) -> StoredProviderActiveGlobalModel {
    StoredProviderActiveGlobalModel::new(provider_id.to_string(), global_model_id.to_string())
        .expect("provider active global model should build")
}

pub fn sample_admin_provider_model(
    id: &str,
    provider_id: &str,
    global_model_id: &str,
    provider_model_name: &str,
) -> StoredAdminProviderModel {
    StoredAdminProviderModel::new(
        id.to_string(),
        provider_id.to_string(),
        global_model_id.to_string(),
        provider_model_name.to_string(),
        Some(json!([{"name": format!("{provider_model_name}-alias"), "priority": 1}])),
        Some(0.02),
        Some(json!({
            "tiers": [{
                "up_to": null,
                "input_price_per_1m": 3.0,
                "output_price_per_1m": 15.0,
            }]
        })),
        Some(true),
        Some(true),
        None,
        Some(false),
        Some(false),
        true,
        true,
        Some(json!({"billing": {"mode": "local"}, "provider_hint": provider_model_name})),
        Some(ts(1_711_000_000)),
        Some(ts(1_711_000_100)),
        Some("gpt-5".to_string()),
        Some("GPT 5".to_string()),
        Some(0.03),
        Some(json!({
            "tiers": [{
                "up_to": null,
                "input_price_per_1m": 4.0,
                "output_price_per_1m": 20.0,
            }]
        })),
        Some(json!(["streaming", "vision"])),
        Some(json!({"streaming": true, "vision": false, "billing": {"currency": "USD"}})),
    )
    .expect("admin provider model should build")
}

pub fn sample_admin_global_model(
    id: &str,
    name: &str,
    display_name: &str,
) -> StoredAdminGlobalModel {
    StoredAdminGlobalModel::new(
        id.to_string(),
        name.to_string(),
        display_name.to_string(),
        true,
        Some(0.03),
        Some(json!({
            "tiers": [{
                "up_to": null,
                "input_price_per_1m": 4.0,
                "output_price_per_1m": 20.0,
            }]
        })),
        Some(json!(["streaming", "vision"])),
        Some(json!({"streaming": true, "vision": false, "billing": {"currency": "USD"}})),
        0,
        0,
        0,
        Some(ts(1_711_000_000)),
        Some(ts(1_711_000_100)),
    )
    .expect("admin global model should build")
}

pub fn sample_public_global_model_with_mappings(
    id: &str,
    name: &str,
    display_name: &str,
    mappings: &[&str],
) -> StoredPublicGlobalModel {
    StoredPublicGlobalModel::new(
        id.to_string(),
        name.to_string(),
        Some(display_name.to_string()),
        true,
        None,
        None,
        None,
        Some(json!({ "model_mappings": mappings })),
        0,
    )
    .expect("public global model should build")
}

/// The fixed administrator identity plus any scenario users, with the admin
/// session the access token names.
fn data_with_repository_and_admin_session(
    data: GatewayDataState,
    session: StoredUserSessionRecord,
) -> GatewayDataState {
    data.with_user_reader(control_user_repository_with_sessions(
        Vec::new(),
        vec![session],
    ))
}

/// Mint a bearer access token for the fixture administrator from a request
/// device id the production gate will accept.
pub fn admin_session_for_device(device_id: &str) -> (StoredUserSessionRecord, String) {
    ensure_test_jwt_secret();
    let user = aether_gateway_fixtures::test_admin_user_record();
    admin_session_and_token(
        &user,
        &format!("session-{device_id}"),
        device_id,
        Utc::now(),
    )
}

/// A non-administrator local user plus the session/token pair for `device_id`.
pub fn non_admin_session_and_token(device_id: &str) -> (StoredUserSessionRecord, String) {
    ensure_test_jwt_secret();
    let now = Utc::now();
    let user = StoredUserAuthRecord::new(
        "user-non-admin".to_string(),
        Some("non-admin@example.com".to_string()),
        true,
        "non_admin".to_string(),
        Some("hash".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        Some(now),
        Some(now),
    )
    .expect("non-admin user should build");
    admin_session_and_token(&user, &format!("session-{device_id}"), device_id, now)
}

/// Attach the admin bearer token and client device id to a request.
pub fn admin_request(builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    builder
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
}

/// Install a catalog data state that also carries the administrator session for
/// `device_id`; returns the data state and the matching access token.
pub fn admin_data_with_device_session(
    data: GatewayDataState,
    device_id: &str,
) -> (GatewayDataState, String) {
    let (session, token) = admin_session_for_device(device_id);
    (data_with_repository_and_admin_session(data, session), token)
}

/// Ensure the data state can authenticate the fixture administrator.
pub fn with_admin_auth(data_state: GatewayDataState) -> GatewayDataState {
    if data_state.has_user_reader() {
        data_state
    } else {
        data_state.with_user_reader(admin_user_repository())
    }
}

/// Run one admin request through the real router and return its buffered
/// response.
///
/// The app's suites called `maybe_build_local_admin_*_response` directly and
/// inspected the returned `Response<Body>`. This adapter sends the same method,
/// URI and JSON body through the full gateway router with the fixture admin
/// session, then rebuilds a response with the same status, headers and body so
/// the migrated assertions stay about the contract rather than transport
/// details.
pub async fn local_admin_response(
    state: &AppState,
    method: http::Method,
    uri: &str,
    body: Option<serde_json::Value>,
) -> axum::response::Response<Body> {
    let data_state = (*state.data_state_for_testkit()).clone();
    let state = state
        .clone()
        .with_data_state_for_testkit(with_admin_auth(data_state));
    let server = SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start");
    let url = format!("{}{}", server.base_url(), uri);
    let mut request = admin_request(reqwest::Client::new().request(method, url));
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("admin request should succeed");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .bytes()
        .await
        .expect("admin response body should read");
    let mut builder = axum::response::Response::builder().status(status);
    *builder
        .headers_mut()
        .expect("response builder should expose headers") = headers;
    builder
        .body(Body::from(bytes))
        .expect("buffered response should build")
}

/// App-facing name used by the migrated provider bodies.
pub async fn local_admin_providers_response(
    state: &AppState,
    method: http::Method,
    uri: &str,
    body: Option<serde_json::Value>,
) -> axum::response::Response<Body> {
    local_admin_response(state, method, uri, body).await
}

/// Spawn an upstream that must never be reached; the counter proves it.
pub async fn start_unreachable_upstream(
    path: &'static str,
) -> (String, Arc<Mutex<usize>>, SpawnedServer) {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        path,
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::OK, Body::from("unexpected upstream hit"))
            }
        }),
    );
    let server = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    (server.base_url().to_string(), upstream_hits, server)
}

/// Shared route-level rejection check used by the provider-query scenarios.
pub async fn assert_admin_provider_query_route(
    path: &str,
    request_payload: serde_json::Value,
    expected_status: StatusCode,
    expected_payload_assertions: impl FnOnce(&serde_json::Value),
) {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        path,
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

    let response = admin_request(
        reqwest::Client::new()
            .post(format!("{gateway_url}{path}"))
            .json(&request_payload),
    )
    .send()
    .await
    .expect("request should succeed");

    assert_eq!(response.status(), expected_status);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    expected_payload_assertions(&payload);
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

/// Response-body helper used by the migrated local-handler bodies.
pub async fn response_json(response: axum::response::Response<Body>) -> serde_json::Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body should read");
    serde_json::from_slice(&bytes).expect("response body should be JSON")
}

/// Drain a buffered response body the way the app bodies did.
pub async fn response_bytes(response: axum::response::Response<Body>) -> Bytes {
    axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body should read")
}

// Keep the imported repository trait in scope for scenario-side generics.
#[allow(unused)]
fn _assert_reader_object_safe(_: &dyn ProviderCatalogReadRepository) {}

// Fixture types referenced by scenario-local helper signatures.
#[allow(unused)]
fn _fixture_types(
    _endpoint: &StoredProviderCatalogEndpoint,
    _provider: &StoredProviderCatalogProvider,
    _candidate: serde_json::Value,
) {
}
