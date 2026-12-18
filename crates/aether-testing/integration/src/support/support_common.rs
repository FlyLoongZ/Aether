//! Helpers shared by every integration-test support module.
//!
//! The support modules live in this library crate, so scenarios import them
//! normally instead of carrying private copies. This module holds the helpers
//! that used to be copied into each of them; it only depends on the public
//! `aether_testkit` and `aether_gateway_fixtures` surfaces.

#![allow(dead_code)] // every target links only part of this module

use std::time::Duration;

use aether_gateway_fixtures::test_admin_access_token;
pub use aether_gateway_fixtures::{sha256_hex, TEST_ADMIN_DEVICE_ID};
use aether_testkit::SpawnedServer;
use axum::Router;

/// Install a deterministic JWT secret before any test token is minted.
pub fn ensure_test_jwt_secret() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        if std::env::var("JWT_SECRET_KEY").is_err() {
            std::env::set_var(
                "JWT_SECRET_KEY",
                "aether-integration-shared-jwt-secret-0123456789abcdef",
            );
        }
    });
}

/// Wait for a condition that a background task satisfies.
pub async fn wait_until(timeout_ms: u64, mut predicate: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        if predicate() {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met within {timeout_ms}ms"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Hex SHA-256 of an API key, as the API-key record stores it.
pub fn hash_api_key(value: &str) -> String {
    sha256_hex(value)
}

/// Hex SHA-256 of a management token.
pub fn hash_management_token(value: &str) -> String {
    sha256_hex(value)
}

/// The stable administrator access token, after installing the test secret.
pub fn admin_access_token() -> &'static str {
    ensure_test_jwt_secret();
    test_admin_access_token()
}

/// Attach the administrator bearer token and client device id to a request.
pub fn admin_request(builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    builder
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
}

/// Spawn an arbitrary router on a loopback port.
pub async fn start_server(router: Router) -> (String, SpawnedServer) {
    let server = SpawnedServer::start(router)
        .await
        .expect("test server should start");
    (server.base_url().to_string(), server)
}

/// Seal a provider-key auth config the way production stores it.
pub fn sample_bound_auth_config(provider_id: &str, key_id: &str, plaintext: &str) -> String {
    aether_gateway_fixtures::seal_catalog_auth_config(provider_id, key_id, plaintext)
}
