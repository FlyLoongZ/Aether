//! Fixtures shared by the migrated front-door integration scenarios.
//!
//! These were copied out of the gateway's private `#[cfg(test)]` modules so the
//! scenarios can run against the public `testkit` surface. App-independent
//! fixtures come from `aether_gateway_fixtures`; only the helpers that need the
//! gateway's OAuth/auth shapes stay here.

#![allow(dead_code)] // every integration target links only part of this module

use std::sync::{Arc, Mutex};

use aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
use aether_data_contracts::repository::wallet::StoredWalletSnapshot;
use aether_gateway_fixtures::build_test_auth_token;
#[allow(unused_imports)] // the scenario sets that use timestamps import this shared helper
pub use aether_gateway_fixtures::ts;
use aether_testkit::SpawnedServer;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::routing::any;
use axum::Router;
use chrono::{DateTime, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};

/// Install a deterministic JWT secret for scenarios that mint or verify local
/// auth access tokens.
///
/// The gateway only falls back to its built-in test secret in its own
/// `cfg(test)` build; an integration target must provide one. The literal is
/// neither the built-in test secret nor a known insecure default, because the
/// production validator rejects both.
pub fn ensure_test_jwt_secret() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        if std::env::var("JWT_SECRET_KEY").is_err() {
            std::env::set_var(
                "JWT_SECRET_KEY",
                "aether-integration-frontdoor-jwt-secret-0123456789abcdef",
            );
        }
    });
}

/// Catch-all upstream that records every proxied request.
///
/// The front-door scenarios assert that these routes are answered locally and
/// never reach the fallback proxy; keeping the counter in the test lets the
/// assertion stay about behavior instead of a missing mock.
pub async fn start_unproxied_upstream() -> (SpawnedServer, Arc<Mutex<usize>>) {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().route(
        "/{*path}",
        any(move |_request: Request| {
            let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
            async move {
                *upstream_hits_inner
                    .lock()
                    .expect("upstream hit counter should lock") += 1;
                (StatusCode::OK, Body::from("proxied"))
            }
        }),
    );
    let server = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    (server, upstream_hits)
}

pub fn assert_no_upstream_hits(upstream_hits: &Arc<Mutex<usize>>) {
    assert_eq!(
        *upstream_hits
            .lock()
            .expect("upstream hit counter should lock"),
        0
    );
}

pub fn sample_identity_oauth_provider(provider_type: &str) -> StoredOAuthProviderConfig {
    StoredOAuthProviderConfig::new(
        provider_type.to_string(),
        "Linux DO".to_string(),
        "client-id".to_string(),
        "https://backend.example.com/oauth/callback".to_string(),
        "https://frontend.example.com/auth/callback".to_string(),
    )
    .expect("oauth provider config should build")
    .with_config_fields(
        None,
        Some("https://connect.linux.do/oauth2/authorize".to_string()),
        Some("https://connect.linux.do/oauth2/token".to_string()),
        Some("https://connect.linux.do/api/user".to_string()),
        Some(vec!["openid".to_string()]),
        Some(serde_json::json!({"email": "email"})),
        None,
        None,
        true,
    )
}

pub fn oauth_login_cookie_name(state_nonce: &str) -> String {
    format!(
        "__Host-aether_oauth_login_{}",
        hex::encode(Sha256::digest(state_nonce.as_bytes()))
    )
}

pub fn oauth_state_from_authorize_location(location: &str) -> String {
    reqwest::Url::parse(location)
        .expect("authorize location should be a URL")
        .query_pairs()
        .find_map(|(key, value)| (key == "state").then(|| value.into_owned()))
        .expect("authorize location should include state")
}

pub fn cookie_pair_from_set_cookie(set_cookie: &str) -> String {
    set_cookie
        .split(';')
        .next()
        .expect("Set-Cookie should include a cookie pair")
        .to_string()
}

pub fn build_oauth_test_access_token(
    user: &StoredUserAuthRecord,
    session_id: &str,
    expires_at: DateTime<Utc>,
) -> String {
    build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".to_string(), json!(user.id)),
            ("role".to_string(), json!(user.role)),
            (
                "created_at".to_string(),
                json!(user.created_at.map(|value| value.to_rfc3339())),
            ),
            ("session_id".to_string(), json!(session_id)),
        ]),
        expires_at,
    )
}

pub fn sample_auth_user(now: DateTime<Utc>) -> StoredUserAuthRecord {
    StoredUserAuthRecord::new(
        "user-auth-1".to_string(),
        Some("alice@example.com".to_string()),
        true,
        "alice".to_string(),
        Some("$2y$10$.OBQfixAECpsb8V/VS3csOMf00x2E/jD/gnud20t6RG0yiQosyOZ2".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        Some(now),
        Some(now),
    )
    .expect("auth user should build")
}

pub fn sample_auth_wallet(user_id: &str, now: DateTime<Utc>) -> StoredWalletSnapshot {
    StoredWalletSnapshot::new(
        "wallet-auth-1".to_string(),
        Some(user_id.to_string()),
        None,
        12.5,
        3.0,
        "finite".to_string(),
        "USD".to_string(),
        "active".to_string(),
        20.0,
        4.5,
        0.0,
        0.0,
        now,
    )
    .expect("wallet should build")
}

pub fn sample_auth_session(
    user_id: &str,
    session_id: &str,
    client_device_id: &str,
    refresh_token: &str,
    now: DateTime<Utc>,
) -> StoredUserSessionRecord {
    StoredUserSessionRecord::new(
        session_id.to_string(),
        user_id.to_string(),
        client_device_id.to_string(),
        None,
        StoredUserSessionRecord::hash_refresh_token(refresh_token),
        None,
        None,
        Some(now),
        Some(now + chrono::Duration::days(7)),
        None,
        None,
        Some("127.0.0.1".to_string()),
        Some("AetherTest/1.0".to_string()),
        Some(now),
        Some(now),
    )
    .expect("auth session should build")
}
