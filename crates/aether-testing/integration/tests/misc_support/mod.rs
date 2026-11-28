//! Fixtures shared by the last C1 migration batch (`data`, `audit`,
//! `operational_auth`, `concurrency`).
//!
//! The gateway's own suite lived inside the app, so it could rely on the
//! `#[cfg(test)]` auth stores, the private `AppState` builders and the
//! `crate::tests` helpers. An integration build has none of those: the
//! administrator user/session used by the operational-audit scenarios is
//! seeded into the data layer where the production admin gate reads it, and
//! every scenario authenticates through the real local access-token path.

#![allow(dead_code)] // every integration target links only part of this module
#![allow(unused_imports)]

use std::sync::Arc;

use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::management_tokens::{
    StoredManagementToken, StoredManagementTokenUserSummary, StoredManagementTokenWithUser,
};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::usage::StoredRequestUsageAudit;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
use aether_data_memory::management_tokens::InMemoryManagementTokenRepository;
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_gateway::{build_router_with_state, AppState, UsageRuntimeConfig};
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use chrono::{DateTime, Utc};
use serde_json::json;

pub use aether_gateway_fixtures::{
    build_test_auth_token, local_openai_auth_snapshot, local_openai_candidate_row,
    local_openai_endpoint, local_openai_key, local_openai_provider, sample_auth_snapshot_with,
    seal_auth_api_key, seal_catalog_api_key, seal_catalog_auth_config, seal_provider_ops_config,
    sha256_hex, ts, FixtureKeyRing, LocalOpenAiSpec, DEV_ENCRYPTION_KEY,
};

/// Device id the operational-admin session scenarios authenticate with.
pub const OPERATIONAL_ADMIN_DEVICE_ID: &str = "device-operational-admin";

/// Install a JWT secret the gateway's production resolver accepts.
///
/// An integration build is not `cfg(test)`, so the gateway has no built-in
/// test secret fallback; the same stable value the other migrated suites use
/// keeps token minting and decoding in agreement.
pub fn ensure_test_jwt_secret() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        if std::env::var("JWT_SECRET_KEY").is_err() {
            std::env::set_var(
                "JWT_SECRET_KEY",
                "aether-integration-misc-jwt-secret-0123456789abcdef",
            );
        }
    });
}

/// Hex SHA-256 of a plaintext API key, as the API-key record stores it.
pub fn hash_api_key(value: &str) -> String {
    sha256_hex(value)
}

/// Hex SHA-256 of a plaintext management token, as the token row stores it.
pub fn hash_token(value: &str) -> String {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

/// The two-argument auth snapshot the data/audit suites used: `gpt-4.1` only.
pub fn sample_auth_snapshot(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        json!(["openai"]),
        json!(["openai:chat"]),
        json!(["gpt-4.1"]),
    )
}

pub fn sample_provider_catalog_provider() -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        "provider-1".to_string(),
        "OpenAI".to_string(),
        Some("https://openai.com".to_string()),
        "custom".to_string(),
    )
    .expect("provider should build")
}

pub fn sample_provider_catalog_endpoint() -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        "endpoint-1".to_string(),
        "provider-1".to_string(),
        "openai:chat".to_string(),
        Some("openai".to_string()),
        Some("chat".to_string()),
        true,
    )
    .expect("endpoint should build")
}

pub fn sample_provider_catalog_key() -> StoredProviderCatalogKey {
    StoredProviderCatalogKey::new(
        "provider-key-1".to_string(),
        "provider-1".to_string(),
        "prod-key".to_string(),
        "api_key".to_string(),
        Some(serde_json::json!({"cache_1h": true})),
        true,
    )
    .expect("key should build")
}

pub fn sample_request_usage(request_id: &str) -> StoredRequestUsageAudit {
    StoredRequestUsageAudit::new(
        "usage-1".to_string(),
        request_id.to_string(),
        Some("user-1".to_string()),
        Some("api-key-1".to_string()),
        Some("alice".to_string()),
        Some("default".to_string()),
        "OpenAI".to_string(),
        "gpt-4.1".to_string(),
        Some("gpt-4.1-mini".to_string()),
        Some("provider-1".to_string()),
        Some("endpoint-1".to_string()),
        Some("provider-key-1".to_string()),
        Some("chat".to_string()),
        Some("openai:chat".to_string()),
        Some("openai".to_string()),
        Some("chat".to_string()),
        Some("openai:chat".to_string()),
        Some("openai".to_string()),
        Some("chat".to_string()),
        true,
        false,
        120,
        40,
        160,
        0.24,
        0.36,
        Some(200),
        None,
        None,
        Some(450),
        Some(120),
        "completed".to_string(),
        "settled".to_string(),
        ts(100),
        ts(101),
        Some(ts(102)),
    )
    .expect("usage should build")
}

/// A local admin access token plus the user and session records it validates
/// against.
///
/// The app's `issue_test_admin_access_token` / `issue_operational_session_access_token`
/// created these rows in the `cfg(test)` auth stores; an integration build
/// seeds the same records into the data layer and mints the equally-shaped
/// token with the shared fixture signer.
pub struct OperationalSessionFixture {
    pub user: StoredUserAuthRecord,
    pub session: StoredUserSessionRecord,
    pub access_token: String,
}

pub fn issue_operational_session(client_device_id: &str, role: &str) -> OperationalSessionFixture {
    ensure_test_jwt_secret();
    let now = Utc::now();
    let user = StoredUserAuthRecord::new(
        format!("operational-{role}-user"),
        Some(format!("operational-{role}@example.com")),
        true,
        format!("operational_{role}"),
        Some("hash".to_string()),
        role.to_string(),
        "local".to_string(),
        true,
        false,
        Some(now),
        Some(now),
    )
    .expect("operational user should build");
    let session_id = format!("session-operational-{role}");
    let refresh_token = format!("refresh-{session_id}");
    let session = StoredUserSessionRecord::new(
        session_id.clone(),
        user.id.clone(),
        client_device_id.to_string(),
        None,
        StoredUserSessionRecord::hash_refresh_token(&refresh_token),
        None,
        None,
        Some(now),
        Some(now + chrono::Duration::days(7)),
        None,
        None,
        Some("127.0.0.1".to_string()),
        Some("operational-auth-test".to_string()),
        Some(now),
        Some(now),
    )
    .expect("operational session should build");
    let access_token = build_test_auth_token(
        "access",
        serde_json::Map::from_iter([
            ("user_id".to_string(), json!(user.id)),
            ("role".to_string(), json!(role)),
            (
                "created_at".to_string(),
                json!(user.created_at.map(|value| value.to_rfc3339())),
            ),
            ("session_id".to_string(), json!(session_id)),
        ]),
        now + chrono::Duration::hours(12),
    );
    OperationalSessionFixture {
        user,
        session,
        access_token,
    }
}

pub fn operational_user_repository<I, S>(users: I, sessions: S) -> Arc<InMemoryUserReadRepository>
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
    S: IntoIterator<Item = StoredUserSessionRecord>,
{
    Arc::new(InMemoryUserReadRepository::seed_auth_users(users).with_user_sessions(sessions))
}

/// Attach the fixture's user/session to a data state and build the gateway.
pub fn state_with_operational_session(
    data: GatewayDataState,
    fixture: &OperationalSessionFixture,
) -> AppState {
    state_with_operational_session_user(data, fixture, fixture.user.clone())
}

/// Build the gateway around a prepared data state.
pub fn app_state_with_data_state(data: GatewayDataState) -> AppState {
    ensure_test_jwt_secret();
    AppState::new()
        .expect("gateway state should build")
        .with_data_state_for_testkit(data)
}

/// [`state_with_operational_session`] with a deliberately mutated user record
/// (stale security version, replaced identity), to match the app's
/// `with_auth_users_for_tests` re-seeding.
pub fn state_with_operational_session_user(
    data: GatewayDataState,
    fixture: &OperationalSessionFixture,
    user: StoredUserAuthRecord,
) -> AppState {
    ensure_test_jwt_secret();
    let data = data.with_user_reader(operational_user_repository(
        vec![user],
        vec![fixture.session.clone()],
    ));
    AppState::new()
        .expect("gateway state should build")
        .with_data_state_for_testkit(data)
}

/// Inject a freshly issued operational-admin session into an already-built
/// state (e.g. one carrying concurrency limits), returning the token.
pub fn with_operational_admin_session(state: AppState) -> (AppState, String) {
    let fixture = issue_operational_session(OPERATIONAL_ADMIN_DEVICE_ID, "admin");
    let data =
        (*state.data_state_for_testkit())
            .clone()
            .with_user_reader(operational_user_repository(
                vec![fixture.user.clone()],
                vec![fixture.session.clone()],
            ));
    let state = state.with_data_state_for_testkit(data);
    (state, fixture.access_token)
}

/// Build a gateway data state with an operational-admin session and spawn the
/// real router on a loopback port.
pub async fn start_authenticated_operational_server(state: AppState) -> (SpawnedServer, String) {
    let (state, access_token) = with_operational_admin_session(state);
    let server = SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start");
    (server, access_token)
}

/// A client that authenticates as the operational administrator: bearer token
/// plus the matching `x-client-device-id`.
pub fn authenticated_operational_client(access_token: &str) -> reqwest::Client {
    authenticated_operational_client_with_builder(reqwest::Client::builder(), access_token)
}

pub fn authenticated_operational_client_with_builder(
    builder: reqwest::ClientBuilder,
    access_token: &str,
) -> reqwest::Client {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::AUTHORIZATION,
        format!("Bearer {access_token}")
            .parse()
            .expect("operational authorization header should build"),
    );
    headers.insert(
        "x-client-device-id",
        OPERATIONAL_ADMIN_DEVICE_ID
            .parse()
            .expect("operational device header should build"),
    );
    builder
        .default_headers(headers)
        .build()
        .expect("operational client should build")
}

/// One management-token row plus its joined user summary, as seeded by the
/// operational-auth scenarios.
pub fn management_token(
    token_id: &str,
    user_id: &str,
    permissions: &[&str],
) -> StoredManagementTokenWithUser {
    let token = StoredManagementToken::new(
        token_id.to_string(),
        user_id.to_string(),
        token_id.to_string(),
    )
    .expect("management token should build")
    .with_permissions(Some(serde_json::json!(permissions)))
    .with_runtime_fields(Some(ts(4_102_444_800)), None, None, 0, true);
    let user = StoredManagementTokenUserSummary::new(
        user_id.to_string(),
        Some("operational-admin@example.com".to_string()),
        "operational_admin".to_string(),
        "admin".to_string(),
    )
    .expect("management token user should build");
    StoredManagementTokenWithUser::new(token, user)
}

pub async fn state_with_management_tokens(
    tokens: Vec<(&'static str, StoredManagementTokenWithUser)>,
) -> AppState {
    state_with_management_tokens_for_role(tokens, "admin").await
}

/// Seed a management-token repository and the user record the token
/// authenticates as.
///
/// The app rewrote the fixture token's owner to the user it had just created
/// through the `cfg(test)` store; here the same owner is re-written to a user
/// seeded in the data-layer user reader.
pub async fn state_with_management_tokens_for_role(
    tokens: Vec<(&'static str, StoredManagementTokenWithUser)>,
    role: &str,
) -> AppState {
    ensure_test_jwt_secret();
    let now = Utc::now();
    let user = StoredUserAuthRecord::new(
        "operational-management-token-user".to_string(),
        Some("operational-admin@example.com".to_string()),
        true,
        "operational_admin".to_string(),
        Some("hash".to_string()),
        role.to_string(),
        "local".to_string(),
        true,
        false,
        Some(now),
        Some(now),
    )
    .expect("management token owner should build");
    let items = tokens
        .iter()
        .map(|(_, token)| {
            let mut token = token.clone();
            token.token.user_id = user.id.clone();
            token.user.id = user.id.clone();
            token
        })
        .collect::<Vec<_>>();
    let hashes = tokens
        .into_iter()
        .zip(items.iter())
        .map(|((raw, _), token)| (hash_token(raw), token.token.id.clone()))
        .collect::<Vec<_>>();
    let repository = Arc::new(InMemoryManagementTokenRepository::seed_with_hashes(
        items, hashes,
    ));
    let data = GatewayDataState::with_management_token_repository_for_tests(repository)
        .with_user_reader(operational_user_repository(vec![user], Vec::new()));
    AppState::new()
        .expect("gateway state should build")
        .with_data_state_for_testkit(data)
}

/// Wait up to `timeout_ms` for a synchronous predicate.
pub async fn wait_until(timeout_ms: u64, mut predicate: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        if predicate() {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met within {timeout_ms}ms"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}
