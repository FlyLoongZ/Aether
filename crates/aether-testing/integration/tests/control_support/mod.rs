//! Fixtures shared by the migrated control-plane admin scenarios.
//!
//! The gateway's own suite kept these helpers in private `#[cfg(test)]`
//! modules. This copy only depends on the public `testkit` surface:
//! `build_router_with_state`, `AppState::with_data_state_for_testkit`, the
//! in-memory repositories, and the app-independent `aether_gateway_fixtures`
//! crate. The fixed administrator identity is seeded through the data-layer
//! user reader because an integration build has no `AppState::auth_user_store`
//! or `auth_session_store`; the production admin gate reads both through the
//! data layer either way.

#![allow(dead_code)] // every integration target links only part of this module
#![allow(unused_imports)]

#[path = "../frontdoor_support/mod.rs"]
mod frontdoor_support;

use std::sync::Arc;
use std::time::Duration;

use aether_data_contracts::repository::proxy_nodes::StoredProxyNode;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_data_memory::wallet::InMemoryWalletRepository;
use aether_gateway::{build_router_with_state, AppState};
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use axum::Router;
use chrono::{DateTime, Utc};
use serde_json::json;

pub use aether_gateway_fixtures::{
    build_test_auth_token, sample_endpoint_with_health_score, sample_key, sample_provider,
    seal_catalog_api_key, seal_catalog_auth_config, seal_provider_ops_config, sha256_hex,
    test_admin_session_record, test_admin_user_record, ts, FixtureKeyRing, DEV_ENCRYPTION_KEY,
    TEST_ADMIN_DEVICE_ID, TEST_ADMIN_SESSION_ID,
};
pub use frontdoor_support::ensure_test_jwt_secret;

/// Wait up to `timeout_ms` for a synchronous predicate, panicking on timeout
/// like the app's own test helper (the testkit variant returns `bool` and takes
/// an async predicate).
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

/// The stable JWT secret is installed before the fixed administrator token is
/// minted or verified. The gateway only falls back to its built-in test secret
/// in its own `cfg(test)` build, so an integration target must provide one.
pub fn admin_access_token() -> &'static str {
    ensure_test_jwt_secret();
    aether_gateway_fixtures::test_admin_access_token()
}

/// Spawn an arbitrary router (upstream stub, gateway, ...) on a loopback port.
pub async fn start_server(router: Router) -> (String, SpawnedServer) {
    let server = spawn_server(router).await;
    (server.base_url().to_string(), server)
}

/// Spawn the real gateway router on a loopback port.
pub async fn spawn_gateway(state: AppState) -> SpawnedServer {
    spawn_server(build_router_with_state(state)).await
}

/// Retry the reserve-then-bind step when another parallel test grabbed the
/// just-released ephemeral port between the two syscalls.
async fn spawn_server(router: Router) -> SpawnedServer {
    for attempt in 0..20 {
        match SpawnedServer::start(router.clone()).await {
            Ok(server) => return server,
            Err(err) if err.kind() == std::io::ErrorKind::AddrInUse && attempt < 19 => {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Err(err) => panic!("test server should start: {err}"),
        }
    }
    unreachable!("spawn_server retry loop always returns or panics")
}

/// User repository carrying the fixed administrator user/session the admin
/// routes authenticate against.
pub fn admin_user_repository() -> Arc<InMemoryUserReadRepository> {
    control_user_repository(Vec::<StoredUserAuthRecord>::new())
}

/// User repository that carries the fixed administrator identity plus the
/// scenario's own users (seeded into the data layer where the admin gate reads
/// user and session state).
pub fn control_user_repository<I>(users: I) -> Arc<InMemoryUserReadRepository>
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
{
    control_user_repository_with_sessions(users, Vec::<StoredUserSessionRecord>::new())
}

/// [`control_user_repository`] with additional scenario sessions.
pub fn control_user_repository_with_sessions<I, S>(
    users: I,
    sessions: S,
) -> Arc<InMemoryUserReadRepository>
where
    I: IntoIterator<Item = StoredUserAuthRecord>,
    S: IntoIterator<Item = StoredUserSessionRecord>,
{
    let mut all_users = vec![test_admin_user_record()];
    all_users.extend(users);
    let mut all_sessions = vec![test_admin_session_record(
        TEST_ADMIN_SESSION_ID,
        TEST_ADMIN_DEVICE_ID,
    )];
    all_sessions.extend(sessions);
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users(all_users).with_user_sessions(all_sessions),
    )
}

/// Empty wallet repository for data states that must expose wallet write
/// capability (the admin user/system import gates check it before mutating).
pub fn empty_wallet_repository() -> Arc<InMemoryWalletRepository> {
    Arc::new(InMemoryWalletRepository::seed(Vec::<
        aether_data_contracts::repository::wallet::StoredWalletSnapshot,
    >::new()))
}

/// Data-state builder shared by the control scenarios.
///
/// Every admin request resolves its bearer session through the data layer, so
/// each fixture data state must also carry the fixed administrator user and
/// session unless the scenario seeded its own repository explicitly.
pub trait ControlAppStateExt {
    fn with_control_data_state(self, data: GatewayDataState) -> AppState;
}

impl ControlAppStateExt for AppState {
    fn with_control_data_state(self, data: GatewayDataState) -> AppState {
        ensure_test_jwt_secret();
        self.with_data_state_for_testkit(
            data.with_encryption_key_for_tests(DEV_ENCRYPTION_KEY)
                .with_user_reader(admin_user_repository()),
        )
    }
}

/// Gateway state with admin authentication available and no other data.
pub fn admin_state() -> AppState {
    ensure_test_jwt_secret();
    AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(
            GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY)
                .with_user_reader(admin_user_repository()),
        )
}

/// Administrator auth without an admin system-config store, so routes that
/// require persisted config fail closed instead of seeing a test-only map.
pub fn admin_state_without_system_config_store() -> AppState {
    ensure_test_jwt_secret();
    AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(
            GatewayDataState::disabled().with_user_reader(admin_user_repository()),
        )
}

/// Gateway state backed only by the given user repository (plus admin auth).
pub fn admin_state_with_user_repository(
    user_repository: Arc<InMemoryUserReadRepository>,
) -> AppState {
    ensure_test_jwt_secret();
    AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(
            GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY)
                .with_user_reader(user_repository),
        )
}

/// An administrator user record shaped like the one the login path creates.
pub fn sample_control_admin_user(id: &str, now: DateTime<Utc>) -> StoredUserAuthRecord {
    StoredUserAuthRecord::new(
        id.to_string(),
        Some("admin@example.com".to_string()),
        true,
        "admin".to_string(),
        Some("hash".to_string()),
        "admin".to_string(),
        "local".to_string(),
        true,
        false,
        Some(now),
        Some(now),
    )
    .expect("control admin user should build")
}

/// A local access token for `user` plus the matching session record.
pub fn admin_session_and_token(
    user: &StoredUserAuthRecord,
    session_id: &str,
    device_id: &str,
    now: DateTime<Utc>,
) -> (StoredUserSessionRecord, String) {
    let refresh_token = format!("refresh-{session_id}");
    let session = StoredUserSessionRecord::new(
        session_id.to_string(),
        user.id.clone(),
        device_id.to_string(),
        None,
        StoredUserSessionRecord::hash_refresh_token(&refresh_token),
        None,
        None,
        Some(now),
        Some(now + chrono::Duration::days(7)),
        None,
        None,
        Some("127.0.0.1".to_string()),
        Some("admin-test".to_string()),
        Some(now),
        Some(now),
    )
    .expect("admin session should build");
    ensure_test_jwt_secret();
    let token = build_test_auth_token(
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
        now + chrono::Duration::hours(12),
    );
    (session, token)
}

/// Provider catalog endpoint fixture with the health score the control suite
/// expects (`aether_gateway_fixtures::sample_endpoint` leaves it unset).
pub fn sample_endpoint(
    id: &str,
    provider_id: &str,
    api_format: &str,
    base_url: &str,
) -> aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint {
    sample_endpoint_with_health_score(id, provider_id, api_format, base_url, Some(0.9))
}

/// Proxy-node fixture with the manual proxy fields and generation the control
/// suite expects.
pub fn sample_proxy_node(node_id: &str) -> StoredProxyNode {
    const PROXY_NODE_TEST_GENERATION: &str = "test-generation-1";
    StoredProxyNode::new(
        node_id.to_string(),
        "proxy-node-1".to_string(),
        "127.0.0.1".to_string(),
        0,
        "online".to_string(),
    )
    .expect("proxy node should build")
    .with_manual_proxy_fields(Some("http://127.0.0.1:1".to_string()), None, None)
    .with_runtime_fields(
        Some("test".to_string()),
        Some("system".to_string()),
        Some(ts(1_710_000_000)),
        None,
        Some(ts(1_709_000_000)),
        Some(ts(1_710_000_100)),
    )
    .with_node_generation(PROXY_NODE_TEST_GENERATION.to_string())
}

/// Seal a proxy-node password the way the gateway stores it.
///
/// `aether_gateway::state::seal_proxy_node_password_for_tests` is `cfg(test)`
/// only. The purpose framing below is the production v2 binding the reader
/// validates; the key is the same development key every credential fixture
/// uses.
pub fn seal_proxy_node_password_for_testkit(node_id: &str, plaintext: &str) -> String {
    let scope = "manual-proxy";
    let field = "password";
    let purpose = format!(
        "proxy-node-secret-bound-v2\0scope-bytes={}\0{scope}\0field-bytes={}\0{field}\0node-id-bytes={}\0{node_id}",
        scope.len(),
        field.len(),
        node_id.len(),
    );
    aether_system_config::seal_runtime_secret_payload_with_encryption_key(
        Some(DEV_ENCRYPTION_KEY),
        &purpose,
        plaintext,
    )
    .expect("proxy node password should seal for tests")
}
