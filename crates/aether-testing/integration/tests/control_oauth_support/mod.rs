//! Fixtures shared by the migrated admin provider-OAuth integration scenarios.
//!
//! The gateway's own `tests::control::admin::oauth` suite kept these helpers in
//! private `#[cfg(test)]` modules. This copy only depends on the public
//! `testkit` surface plus the two `testkit` seams the migration added for the
//! `#[cfg(test)]`-only provider-OAuth token-URL override table and its local
//! endpoint trust check. The ephemeral OAuth stores are seeded by writing the
//! same sealed runtime-KV records the crate writes, since the app's echo maps
//! are `cfg(test)`-only.

#![allow(dead_code)] // every integration target links only part of this module
#![allow(unused_imports)]

pub use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use aether_contracts::{ExecutionPlan, EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER};
pub use aether_data_contracts::repository::background_tasks::BackgroundTaskReadRepository;
pub use aether_data_contracts::repository::management_tokens::ManagementTokenReadRepository;
pub use aether_data_contracts::repository::oauth_providers::OAuthProviderReadRepository;
pub use aether_data_contracts::repository::pool_scores::{
    GetPoolMemberScoresByIdsQuery, PoolMemberHardState, PoolMemberIdentity, PoolMemberProbeStatus,
    PoolScoreReadRepository, PoolScoreScope, StoredPoolMemberScore, UpsertPoolMemberScore,
};
pub use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyCredentialsCasUpdate, ProviderCatalogReadRepository,
    ProviderCatalogWriteRepository, StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
};
pub use aether_data_contracts::repository::users::UserReadRepository;
pub use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
pub use aether_data_memory::background_tasks::InMemoryBackgroundTaskRepository;
pub use aether_data_memory::management_tokens::InMemoryManagementTokenRepository;
pub use aether_data_memory::oauth_providers::InMemoryOAuthProviderRepository;
pub use aether_data_memory::pool_scores::InMemoryPoolMemberScoreRepository;
pub use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
pub use aether_data_memory::proxy_nodes::InMemoryProxyNodeRepository;
pub use aether_data_memory::users::InMemoryUserReadRepository;
pub use aether_gateway::{build_router_with_state, AppState};
pub use aether_gateway_data::GatewayDataState;
pub use aether_system_config::runtime_secret_payload_is_sealed;
pub use axum::body::{to_bytes, Body, Bytes};
pub use axum::response::{IntoResponse, Response};
pub use axum::routing::{any, get, post};
pub use axum::{extract::Request, Json, Router};
pub use chrono::{DateTime, Utc};
pub use http::{HeaderMap, HeaderValue, StatusCode};
pub use serde_json::{json, Value};

pub use aether_gateway_fixtures::{
    build_test_auth_token, sample_endpoint_with_health_score, sample_key, sample_provider,
    seal_catalog_api_key, seal_catalog_auth_config, sha256_hex, test_admin_session_record,
    test_admin_user_record, ts, FixtureKeyRing, DEV_ENCRYPTION_KEY, TEST_ADMIN_ALT_DEVICE_ID,
    TEST_ADMIN_ALT_SESSION_ID, TEST_ADMIN_CREATED_AT_RFC3339, TEST_ADMIN_DEVICE_ID,
    TEST_ADMIN_SESSION_ID, TEST_ADMIN_USER_ID,
};

/// Deterministic JWT secret for the migrated scenarios.
///
/// The gateway only falls back to its built-in test secret in its own
/// `cfg(test)` build; an integration target must provide one.
pub fn ensure_test_jwt_secret() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        if std::env::var("JWT_SECRET_KEY").is_err() {
            std::env::set_var(
                "JWT_SECRET_KEY",
                "aether-integration-control-oauth-jwt-secret-0123456789abcdef",
            );
        }
    });
}

/// Stable access token for the fixed test administrator.
pub fn test_admin_access_token() -> &'static str {
    ensure_test_jwt_secret();
    aether_gateway_fixtures::test_admin_access_token()
}

/// Second valid administrator session, used by session-mismatch scenarios.
pub fn test_admin_alt_access_token() -> &'static str {
    ensure_test_jwt_secret();
    aether_gateway_fixtures::test_admin_alt_access_token()
}

/// Admin auth headers shared by the local admin-route scenarios.
pub fn trusted_admin_headers() -> http::HeaderMap {
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::AUTHORIZATION,
        http::HeaderValue::from_str(&format!("Bearer {}", test_admin_access_token()))
            .expect("admin token should be a valid header value"),
    );
    headers.insert(
        "x-client-device-id",
        http::HeaderValue::from_static(TEST_ADMIN_DEVICE_ID),
    );
    headers
}

/// Attach the same real admin auth to an outgoing request.
pub fn admin_request(builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    builder
        .bearer_auth(test_admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
}

/// Spawn an arbitrary router (upstream stub, gateway, ...) on a loopback port.
pub async fn start_server(router: Router) -> (String, aether_testkit::SpawnedServer) {
    let server = aether_testkit::SpawnedServer::start(router)
        .await
        .expect("test server should start");
    (server.base_url().to_string(), server)
}

/// Spawn the real gateway router on a loopback port.
pub async fn spawn_gateway(state: AppState) -> aether_testkit::SpawnedServer {
    aether_testkit::SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start")
}

/// User repository carrying the fixed administrator user/session the admin
/// routes authenticate against.
pub fn admin_user_repository() -> Arc<InMemoryUserReadRepository> {
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users([test_admin_user_record()]).with_user_sessions(
            [
                test_admin_session_record(TEST_ADMIN_SESSION_ID, TEST_ADMIN_DEVICE_ID),
                test_admin_session_record(TEST_ADMIN_ALT_SESSION_ID, TEST_ADMIN_ALT_DEVICE_ID),
            ],
        ),
    )
}

/// User repository that carries the fixed administrator identity plus the
/// scenario's own users and sessions.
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
    let mut all_sessions = vec![
        test_admin_session_record(TEST_ADMIN_SESSION_ID, TEST_ADMIN_DEVICE_ID),
        test_admin_session_record(TEST_ADMIN_ALT_SESSION_ID, TEST_ADMIN_ALT_DEVICE_ID),
    ];
    all_sessions.extend(sessions);
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users(all_users).with_user_sessions(all_sessions),
    )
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

/// Install an administrator identity on a fixture data state unless the
/// scenario seeded its own user reader.
pub fn with_admin_user_reader(data: GatewayDataState) -> GatewayDataState {
    if data.has_user_reader() {
        data
    } else {
        data.with_user_reader(admin_user_repository())
    }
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
) -> StoredProviderCatalogEndpoint {
    sample_endpoint_with_health_score(id, provider_id, api_format, base_url, Some(0.9))
}

/// Build a provider catalog key using the provider/key-bound v2 envelope the
/// production writes use.
pub fn sample_bound_key(
    id: &str,
    provider_id: &str,
    api_format: &str,
    secret: &str,
) -> StoredProviderCatalogKey {
    sample_key(id, provider_id, api_format, secret)
}

/// Hex SHA-256 of a management token, as the admin save path stores it.
pub fn hash_management_token(value: &str) -> String {
    sha256_hex(value)
}

/// Management-token fixture shaped like the admin list rows.
pub fn sample_management_token(
    token_id: &str,
    user_id: &str,
    username: &str,
    is_active: bool,
) -> aether_data_contracts::repository::management_tokens::StoredManagementTokenWithUser {
    use aether_data_contracts::repository::management_tokens::{
        StoredManagementToken, StoredManagementTokenUserSummary, StoredManagementTokenWithUser,
    };
    let token = StoredManagementToken::new(
        token_id.to_string(),
        user_id.to_string(),
        format!("{username}-token"),
    )
    .expect("management token should build")
    .with_display_fields(
        Some(format!("{username} token")),
        Some("ae_test".to_string()),
        Some(json!(["127.0.0.1"])),
    )
    .with_runtime_fields(
        Some(ts(4_102_444_800)),
        Some(ts(1_711_000_000)),
        Some("127.0.0.1".to_string()),
        7,
        is_active,
    )
    .with_timestamps(Some(ts(1_710_000_000)), Some(ts(1_711_000_100)));
    let user = StoredManagementTokenUserSummary::new(
        user_id.to_string(),
        Some(format!("{username}@example.com")),
        username.to_string(),
        "admin".to_string(),
    )
    .expect("management token user should build");
    StoredManagementTokenWithUser::new(token, user)
}

/// Proxy-node fixture with the manual proxy fields and generation the control
/// suite expects.
pub fn sample_proxy_node(
    node_id: &str,
) -> aether_data_contracts::repository::proxy_nodes::StoredProxyNode {
    const PROXY_NODE_TEST_GENERATION: &str = "test-generation-1";
    aether_data_contracts::repository::proxy_nodes::StoredProxyNode::new(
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

/// OAuth provider fixture with a sealed client secret, as the admin save path
/// would persist it.
pub fn sample_oauth_provider_config(
    provider_type: &str,
) -> aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig {
    use aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig;
    let mut provider = StoredOAuthProviderConfig::new(
        provider_type.to_string(),
        "Linux Do".to_string(),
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
        Some(json!({"email": "email"})),
        Some(json!({"team": true})),
        None,
        true,
    );
    // The client secret is bound to this provider's own destination, so it can
    // only be sealed once the rest of the record exists.
    provider.client_secret_encrypted = Some(
        aether_system_config::seal_identity_oauth_provider_client_secret(
            &FixtureKeyRing,
            &oauth_provider_upsert(&provider),
            "secret-value",
        )
        .expect("identity OAuth client secret should seal"),
    );
    provider
}

/// The upsert record the admin save path would build for `provider`.
pub fn oauth_provider_upsert(
    provider: &aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig,
) -> aether_data_contracts::repository::oauth_providers::UpsertOAuthProviderConfigRecord {
    use aether_data_contracts::repository::oauth_providers::{
        EncryptedSecretUpdate, UpsertOAuthProviderConfigRecord,
    };
    UpsertOAuthProviderConfigRecord {
        provider_type: provider.provider_type.clone(),
        display_name: provider.display_name.clone(),
        client_id: provider.client_id.clone(),
        client_secret_encrypted: EncryptedSecretUpdate::Preserve,
        authorization_url_override: provider.authorization_url_override.clone(),
        token_url_override: provider.token_url_override.clone(),
        userinfo_url_override: provider.userinfo_url_override.clone(),
        scopes: provider.scopes.clone(),
        redirect_uri: provider.redirect_uri.clone(),
        frontend_callback_url: provider.frontend_callback_url.clone(),
        attribute_mapping: provider.attribute_mapping.clone(),
        extra_config: provider.extra_config.clone(),
        icon_url: provider.icon_url.clone(),
        is_enabled: provider.is_enabled,
    }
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

/// Open one persisted provider catalog API key the way production reads it.
pub fn decrypt_persisted_provider_api_key(key: &StoredProviderCatalogKey) -> String {
    let sealed = key
        .encrypted_api_key
        .as_deref()
        .expect("persisted api key should exist");
    aether_system_config::open_provider_catalog_credential(
        &FixtureKeyRing,
        &key.provider_id,
        &key.id,
        aether_system_config::ProviderCatalogCredentialField::ApiKey,
        sealed,
    )
    .expect("persisted api key should decrypt")
    .plaintext
}

/// Open one persisted provider catalog auth config the way production reads
/// it.
pub fn decrypt_persisted_provider_auth_config(key: &StoredProviderCatalogKey) -> String {
    let sealed = key
        .encrypted_auth_config
        .as_deref()
        .expect("persisted auth config should exist");
    aether_system_config::open_provider_catalog_credential(
        &FixtureKeyRing,
        &key.provider_id,
        &key.id,
        aether_system_config::ProviderCatalogCredentialField::AuthConfig,
        sealed,
    )
    .expect("persisted auth config should decrypt")
    .plaintext
}

const PROVIDER_OAUTH_STATE_TTL_SECS: u64 = 600;
const PROVIDER_OAUTH_BATCH_TASK_TTL_SECS: u64 = 24 * 60 * 60;
const PROVIDER_OAUTH_DEVICE_SESSION_TTL_SECS: u64 = 3_600;

/// Restore the app suite's failure signature for a coordinator refresh error.
///
/// The approved testkit seam returns `String`; the app's own suite surfaced the
/// coordinator's typed `InvalidResponse` debug. Scenarios that are expected to
/// fail at that assertion map the rendered message back so the baseline failure
/// signature stays stable.
pub fn normalize_oauth_refresh_error(error: String) -> OAuthRefreshErrorSignature {
    const RENDERED: &str = " oauth refresh returned invalid response";
    if let Some(provider_type) = error.split(RENDERED).next() {
        if error.contains(RENDERED) {
            return OAuthRefreshErrorSignature(format!(
                "InvalidResponse {{ provider_type: \"{provider_type}\", message: \"[REDACTED]\" }}"
            ));
        }
    }
    OAuthRefreshErrorSignature(error)
}

/// Error signature whose `Debug` writes the message verbatim, so `expect`
/// renders the same text the coordinator's typed error debug used.
pub struct OAuthRefreshErrorSignature(String);

impl std::fmt::Debug for OAuthRefreshErrorSignature {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Current Unix seconds, matching `aether_domain_values::provider::state`.
pub fn current_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// The scope every provider-key pool score is filed under.
pub fn provider_key_pool_score_scope() -> PoolScoreScope {
    use aether_data_contracts::repository::pool_scores::{
        POOL_SCORE_CAPABILITY_ACCOUNT, POOL_SCORE_SCOPE_KIND_ACCOUNT,
    };
    PoolScoreScope {
        capability: POOL_SCORE_CAPABILITY_ACCOUNT.to_string(),
        scope_kind: POOL_SCORE_SCOPE_KIND_ACCOUNT.to_string(),
        scope_id: None,
    }
}

/// The stable row id for one provider key's score.
pub fn provider_key_pool_score_id(identity: &PoolMemberIdentity, scope: &PoolScoreScope) -> String {
    let raw = format!(
        "{}:{}:{}:{}:{}:{}:{}",
        identity.pool_kind,
        identity.pool_id,
        identity.member_kind,
        identity.member_id,
        scope.capability,
        scope.scope_kind,
        scope.scope_id.as_deref().unwrap_or("*")
    );
    format!(
        "pms-{:016x}-{:016x}",
        aether_ai_formats::planner_pure::stable_hash(raw.as_bytes()),
        aether_ai_formats::planner_pure::stable_hash(identity.member_id.as_bytes())
    )
}

/// The `AuthInvalid` pool-score row the import scenarios seed before an
/// explicit reauthorization replaces it with a schedulable score.
pub fn auth_invalid_pool_score(key: &StoredProviderCatalogKey) -> StoredPoolMemberScore {
    let identity = PoolMemberIdentity::provider_api_key(key.provider_id.clone(), key.id.clone());
    let scope = provider_key_pool_score_scope();
    let ranked_at = ts(1_700_000_000);
    StoredPoolMemberScore {
        id: provider_key_pool_score_id(&identity, &scope),
        pool_kind: identity.pool_kind,
        pool_id: identity.pool_id,
        member_kind: identity.member_kind,
        member_id: identity.member_id,
        capability: scope.capability,
        scope_kind: scope.scope_kind,
        scope_id: scope.scope_id,
        score: 0.0,
        hard_state: PoolMemberHardState::AuthInvalid,
        score_version: 1,
        score_reason: Value::Null,
        last_ranked_at: Some(ranked_at),
        last_scheduled_at: None,
        last_success_at: None,
        last_failure_at: None,
        failure_count: 0,
        last_probe_attempt_at: None,
        last_probe_success_at: None,
        last_probe_failure_at: None,
        probe_failure_count: 0,
        probe_status: PoolMemberProbeStatus::Never,
        updated_at: ranked_at,
    }
}

pub fn provider_oauth_device_session_storage_key(session_id: &str) -> String {
    format!("device_auth_session:{session_id}")
}

pub fn provider_oauth_device_session_secret_purpose(session_id: &str) -> String {
    format!(
        "provider-oauth-device-session:sha256:{}",
        sha256_hex(&provider_oauth_device_session_storage_key(session_id))
    )
}

pub fn provider_oauth_state_storage_key(nonce: &str) -> String {
    format!("provider_oauth_state:sha256:{}", sha256_hex(nonce))
}

pub fn admin_provider_oauth_state_secret_purpose(nonce: &str) -> String {
    format!(
        "provider-oauth-state:{}",
        provider_oauth_state_storage_key(nonce)
    )
}

pub fn provider_oauth_batch_task_storage_key(task_id: &str) -> String {
    format!("provider_oauth_batch_task:{task_id}")
}

pub fn provider_oauth_batch_task_secret_purpose(task_id: &str) -> String {
    format!(
        "provider-oauth-batch-task:sha256:{}",
        sha256_hex(&provider_oauth_batch_task_storage_key(task_id))
    )
}

pub fn seal_ephemeral_record(
    state: &AppState,
    storage_key: &str,
    purpose: &str,
    plaintext: &str,
    ttl_secs: u64,
    missing_key_message: &str,
) {
    let sealed = aether_system_config::seal_runtime_secret_payload(state, purpose, plaintext)
        .expect(missing_key_message);
    assert!(
        state.runtime_state().kv_set_local_nowait(
            storage_key,
            sealed,
            Some(Duration::from_secs(ttl_secs)),
        ),
        "provider oauth runtime kv should accept test seeds"
    );
}

/// Block on one runtime-KV read from a multi-thread test body.
///
/// The app's `#[cfg(test)]` echo maps answer synchronously; the production read
/// path is async, and the migrated scenarios read the stored record from the
/// same thread that just drove the route.
pub fn runtime_kv_get_sync(state: &AppState, key: &str) -> Option<String> {
    tokio::task::block_in_place(|| {
        tokio::runtime::Handle::current()
            .block_on(state.runtime_state().kv_get(key))
            .expect("provider oauth runtime kv should read")
    })
}

pub fn open_ephemeral_record(state: &AppState, storage_key: &str, purpose: &str) -> Option<String> {
    let sealed = runtime_kv_get_sync(state, storage_key)?;
    aether_system_config::open_runtime_secret_payload(state, purpose, &sealed)
}

/// The app's `#[cfg(test)]` state builders and ephemeral-store readers, exposed
/// to integration targets without touching app internals.
pub trait ControlOAuthAppStateExt {
    fn with_data_state_for_tests(self, data: GatewayDataState) -> AppState;
    fn with_provider_oauth_token_url_for_tests(
        self,
        provider_type: &str,
        token_url: impl Into<String>,
    ) -> AppState;
    fn with_provider_oauth_state_entry_for_tests(self, nonce: &str, payload: Value) -> AppState;
    fn with_provider_oauth_device_session_entry_for_tests(
        self,
        session_id: &str,
        payload: Value,
    ) -> AppState;
    fn with_provider_oauth_batch_task_entry_for_tests(
        self,
        task_id: &str,
        payload: Value,
    ) -> AppState;
    fn with_execution_runtime_sync_override_for_tests<F>(self, override_fn: F) -> AppState
    where
        F: Fn(&ExecutionPlan) -> Result<aether_contracts::ExecutionResult, String>
            + Send
            + Sync
            + 'static;
    fn with_oauth_refresh_coordinator_for_tests(
        self,
        coordinator: aether_provider_transport::LocalOAuthRefreshCoordinator,
    ) -> AppState;
    fn load_provider_oauth_device_session_for_tests(&self, storage_key: &str) -> Option<String>;
    fn load_provider_oauth_batch_task_for_tests(&self, storage_key: &str) -> Option<String>;
}

impl ControlOAuthAppStateExt for AppState {
    fn with_data_state_for_tests(self, data: GatewayDataState) -> AppState {
        ensure_test_jwt_secret();
        self.with_data_state_for_testkit(
            with_admin_user_reader(data).with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
        )
    }

    fn with_provider_oauth_token_url_for_tests(
        self,
        provider_type: &str,
        token_url: impl Into<String>,
    ) -> AppState {
        self.with_provider_oauth_token_url_for_testkit(provider_type, token_url)
    }

    fn with_provider_oauth_state_entry_for_tests(self, nonce: &str, payload: Value) -> AppState {
        let key = provider_oauth_state_storage_key(nonce);
        let purpose = admin_provider_oauth_state_secret_purpose(nonce);
        let plaintext = payload.to_string();
        seal_ephemeral_record(
            &self,
            &key,
            &purpose,
            &plaintext,
            PROVIDER_OAUTH_STATE_TTL_SECS,
            "test provider OAuth state should seal",
        );
        self
    }

    fn with_provider_oauth_device_session_entry_for_tests(
        self,
        session_id: &str,
        mut payload: Value,
    ) -> AppState {
        if let Some(payload) = payload.as_object_mut() {
            payload
                .entry("session_id".to_string())
                .or_insert_with(|| json!(session_id));
            payload
                .entry("initiated_by_user_id".to_string())
                .or_insert_with(|| json!(TEST_ADMIN_USER_ID));
            payload
                .entry("initiated_by_session_id".to_string())
                .or_insert_with(|| json!(TEST_ADMIN_SESSION_ID));
            payload
                .entry("initiated_by_management_token_id".to_string())
                .or_insert_with(|| Value::Null);
        }
        let key = provider_oauth_device_session_storage_key(session_id);
        let purpose = provider_oauth_device_session_secret_purpose(session_id);
        let plaintext = payload.to_string();
        seal_ephemeral_record(
            &self,
            &key,
            &purpose,
            &plaintext,
            PROVIDER_OAUTH_DEVICE_SESSION_TTL_SECS,
            "test provider OAuth device session should seal",
        );
        self
    }

    fn with_provider_oauth_batch_task_entry_for_tests(
        self,
        task_id: &str,
        payload: Value,
    ) -> AppState {
        let key = provider_oauth_batch_task_storage_key(task_id);
        let purpose = provider_oauth_batch_task_secret_purpose(task_id);
        let plaintext = payload.to_string();
        seal_ephemeral_record(
            &self,
            &key,
            &purpose,
            &plaintext,
            PROVIDER_OAUTH_BATCH_TASK_TTL_SECS,
            "test provider OAuth batch task should seal",
        );
        self
    }

    fn with_execution_runtime_sync_override_for_tests<F>(self, override_fn: F) -> AppState
    where
        F: Fn(&ExecutionPlan) -> Result<aether_contracts::ExecutionResult, String>
            + Send
            + Sync
            + 'static,
    {
        self.with_execution_runtime_sync_override_for_testkit(override_fn)
    }

    fn with_oauth_refresh_coordinator_for_tests(
        self,
        coordinator: aether_provider_transport::LocalOAuthRefreshCoordinator,
    ) -> AppState {
        self.with_oauth_refresh_coordinator_for_testkit(coordinator)
    }

    fn load_provider_oauth_device_session_for_tests(&self, storage_key: &str) -> Option<String> {
        let session_id = storage_key
            .strip_prefix("device_auth_session:")
            .unwrap_or(storage_key);
        open_ephemeral_record(
            self,
            storage_key,
            &provider_oauth_device_session_secret_purpose(session_id),
        )
    }

    fn load_provider_oauth_batch_task_for_tests(&self, storage_key: &str) -> Option<String> {
        let task_id = storage_key
            .strip_prefix("provider_oauth_batch_task:")
            .unwrap_or(storage_key);
        open_ephemeral_record(
            self,
            storage_key,
            &provider_oauth_batch_task_secret_purpose(task_id),
        )
    }
}

/// Drive one provider-OAuth management route through the real router.
///
/// The app suite called the local dispatch function directly, which also
/// exposed the `AdminAuditEvent` response extension. HTTP responses do not carry
/// extensions, so migrated scenarios assert the HTTP-visible status/body instead
/// (see the per-test comments).
pub async fn local_admin_provider_oauth_response(
    state: &AppState,
    method: http::Method,
    uri: &str,
    body: Option<serde_json::Value>,
) -> Response<Body> {
    ensure_test_jwt_secret();
    let data = (*state.data_state_for_testkit()).clone();
    let gateway_state = state
        .clone()
        .with_data_state_for_testkit(with_admin_user_reader(data));
    let server = aether_testkit::SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");
    let mut request = reqwest::Client::new()
        .request(method, format!("{}{uri}", server.base_url()))
        .bearer_auth(test_admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("request should succeed");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.bytes().await.expect("body should read");
    drop(server);

    let mut builder = http::Response::builder().status(status.as_u16());
    for (name, value) in headers.iter() {
        builder = builder.header(name, value);
    }
    builder
        .body(Body::from(bytes))
        .expect("provider oauth response should build")
}

pub fn sample_kiro_device_access_token(email: &str) -> String {
    use base64::Engine as _;

    let header =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
        json!({
            "email": email,
            "sub": "kiro-user-123",
        })
        .to_string(),
    );
    format!("{header}.{payload}.sig")
}

pub fn sample_kiro_device_access_token_without_email() -> String {
    use base64::Engine as _;

    let header =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
        json!({
            "sub": "kiro-user-123",
        })
        .to_string(),
    );
    format!("{header}.{payload}.sig")
}

pub fn sample_codex_access_token_with_profile_email(email: &str, account_id: &str) -> String {
    sample_codex_access_token_with_profile_email_and_expiry(email, account_id, Some(2_000_000_000))
}

pub fn sample_codex_access_token_with_profile_email_and_expiry(
    email: &str,
    account_id: &str,
    expires_at: Option<u64>,
) -> String {
    use base64::Engine as _;

    let header =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#);
    let mut claims = json!({
        "iss": "https://auth.openai.com",
        "aud": ["https://api.openai.com/v1"],
        "https://api.openai.com/profile": {
            "email": email,
            "email_verified": true,
        },
        "https://api.openai.com/auth": {
            "chatgpt_account_id": account_id,
        },
    });
    if let Some(expires_at) = expires_at {
        claims["exp"] = json!(expires_at);
    }
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims.to_string());
    format!("{header}.{payload}.sig")
}

pub fn codex_import_token_execution_result(request_id: &str) -> serde_json::Value {
    json!({
        "request_id": request_id,
        "status_code": 200,
        "headers": {
            "content-type": "application/json"
        },
        "body": {
            "json_body": {
                "access_token": "imported-codex-access-token",
                "refresh_token": "imported-codex-refresh-token",
                "token_type": "Bearer",
                "expires_in": 1800,
                "scope": "openid email profile offline_access",
                "email": "alice@example.com",
                "account_id": "acct-codex-123",
                "plan_type": "plus"
            }
        }
    })
}

pub fn codex_quota_execution_result(request_id: &str) -> serde_json::Value {
    json!({
        "request_id": request_id,
        "status_code": 200,
        "headers": {},
        "body": {
            "json_body": {
                "user": {
                    "id": "user-codex-123",
                    "email": "alice@example.com"
                },
                "account": {
                    "id": "acct-codex-123",
                    "plan_type": "plus"
                },
                "plan": {
                    "type": "Plus",
                    "title": "ChatGPT Plus"
                }
            }
        }
    })
}

pub fn assert_single_provider_oauth_refresh_token_plan(plans: &[ExecutionPlan]) -> &ExecutionPlan {
    let token_plans = plans
        .iter()
        .filter(|plan| plan.request_id == "provider-oauth:refresh-token")
        .collect::<Vec<_>>();
    assert_eq!(
        token_plans.len(),
        1,
        "expected exactly one provider-oauth refresh-token plan, got {:?}",
        plans
            .iter()
            .map(|plan| plan.request_id.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        plans.iter().all(|plan| {
            plan.request_id == "provider-oauth:refresh-token"
                || plan.request_id.starts_with("codex-quota:")
        }),
        "unexpected execution plans: {:?}",
        plans
            .iter()
            .map(|plan| plan.request_id.as_str())
            .collect::<Vec<_>>()
    );
    token_plans[0]
}

pub async fn assert_antigravity_oauth_account_uses_google_userinfo_email(
    operation: &str,
    request_body: Value,
) {
    let upstream_hits = Arc::new(Mutex::new(0usize));
    let upstream_hits_clone = Arc::clone(&upstream_hits);
    let upstream = Router::new().fallback(any(move |_request: Request| {
        let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
        async move {
            *upstream_hits_inner.lock().expect("mutex should lock") += 1;
            (StatusCode::OK, Body::from("unexpected upstream hit"))
        }
    }));

    let token_hits = Arc::new(Mutex::new(0usize));
    let token_hits_clone = Arc::clone(&token_hits);
    let user_info_hits = Arc::new(Mutex::new(0usize));
    let user_info_hits_clone = Arc::clone(&user_info_hits);
    let seen_user_info_authorization = Arc::new(Mutex::new(None::<String>));
    let seen_user_info_authorization_clone = Arc::clone(&seen_user_info_authorization);
    let google_server = Router::new()
        .route(
            "/oauth/token",
            post(move || {
                let token_hits_inner = Arc::clone(&token_hits_clone);
                async move {
                    *token_hits_inner.lock().expect("mutex should lock") += 1;
                    Json(json!({
                        "access_token": "antigravity-access-token",
                        "refresh_token": "antigravity-refresh-token",
                        "token_type": "Bearer",
                        "expires_in": 3600,
                        "scope": "https://www.googleapis.com/auth/userinfo.email"
                    }))
                }
            }),
        )
        .route(
            "/oauth/userinfo",
            get(move |headers: HeaderMap| {
                let user_info_hits_inner = Arc::clone(&user_info_hits_clone);
                let seen_authorization_inner = Arc::clone(&seen_user_info_authorization_clone);
                async move {
                    *user_info_hits_inner.lock().expect("mutex should lock") += 1;
                    *seen_authorization_inner.lock().expect("mutex should lock") = headers
                        .get(http::header::AUTHORIZATION)
                        .and_then(|value| value.to_str().ok())
                        .map(ToOwned::to_owned);
                    Json(json!({
                        "email": "new-antigravity@example.com",
                        "verified_email": true,
                        "name": "Antigravity User"
                    }))
                }
            }),
        );

    let mut provider = sample_provider("provider-antigravity", "antigravity", 10);
    provider.provider_type = "antigravity".to_string();
    let endpoint = sample_endpoint(
        "endpoint-antigravity",
        "provider-antigravity",
        "gemini:generate_content",
        "https://daily-cloudcode-pa.googleapis.com",
    );
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        vec![endpoint],
        vec![],
    ));

    let (upstream_url, upstream_handle) = start_server(upstream).await;
    let (google_url, google_handle) = start_server(google_server).await;
    let gateway = build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_repository_for_tests(
                    provider_catalog_repository.clone(),
                )
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
            )
            .with_provider_oauth_state_entry_for_tests(
                "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
                json!({
                    "nonce": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
                    "key_id": "",
                    "provider_id": "provider-antigravity",
                    "provider_type": "antigravity",
                    "pkce_verifier": "verifier-antigravity-123",
                    "initiated_by_user_id": TEST_ADMIN_USER_ID,
                    "initiated_by_session_id": TEST_ADMIN_SESSION_ID,
                    "created_at": current_unix_secs(),
                }),
            )
            .with_provider_oauth_token_url_for_tests(
                "antigravity",
                format!("{google_url}/oauth/token"),
            )
            .with_provider_oauth_token_url_for_tests(
                "antigravity_user_info",
                format!("{google_url}/oauth/userinfo"),
            ),
    );
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!(
            "{gateway_url}/api/admin/provider-oauth/providers/provider-antigravity/{operation}"
        ))
        .bearer_auth(test_admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .json(&request_body)
        .send()
        .await
        .expect("request should succeed");

    let status = response.status();
    let payload: Value = response.json().await.expect("json body should parse");
    assert_eq!(status, StatusCode::OK, "payload={payload}");
    let account_result = if operation == "batch-import" {
        assert_eq!(payload["total"], 1);
        assert_eq!(payload["success"], 1, "payload={payload}");
        assert_eq!(payload["failed"], 0);
        assert_eq!(payload["results"][0]["status"], "success");
        assert_eq!(
            payload["results"][0]["key_name"],
            "new-antigravity@example.com"
        );
        &payload["results"][0]
    } else {
        assert_eq!(payload["provider_type"], "antigravity");
        assert_eq!(payload["email"], "new-antigravity@example.com");
        &payload
    };
    assert_eq!(account_result["replaced"], false);
    assert_eq!(*token_hits.lock().expect("mutex should lock"), 1);
    assert_eq!(*user_info_hits.lock().expect("mutex should lock"), 1);
    assert_eq!(
        seen_user_info_authorization
            .lock()
            .expect("mutex should lock")
            .as_deref(),
        Some("Bearer antigravity-access-token")
    );
    assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

    let key_id = account_result["key_id"]
        .as_str()
        .expect("created key id should be returned")
        .to_string();
    let persisted_keys = provider_catalog_repository
        .list_keys_by_ids(std::slice::from_ref(&key_id))
        .await
        .expect("created key should load");
    let persisted = persisted_keys.first().expect("created key should exist");
    assert_eq!(persisted.name, "new-antigravity@example.com");
    let decrypted_auth_config = decrypt_persisted_provider_auth_config(persisted);
    let auth_config: Value =
        serde_json::from_str(&decrypted_auth_config).expect("auth config json should parse");
    assert_eq!(auth_config["email"], "new-antigravity@example.com");
    assert_eq!(auth_config["refresh_token"], "antigravity-refresh-token");

    gateway_handle.abort();
    google_handle.abort();
    upstream_handle.abort();
    drop(upstream_url);
}

pub async fn run_gateway_manual_kiro_oauth_refresh_maintenance_endpoint_test(
    initial_endpoint: Option<StoredProviderCatalogEndpoint>,
    expected_endpoint_id: Option<&str>,
    expected_endpoint_active: bool,
) {
    let refreshed_access_token = sample_kiro_device_access_token("kiro-refresh@example.com");
    let expected_access_token = refreshed_access_token.clone();
    let refreshed_refresh_token = "s".repeat(120);
    let expected_refresh_token = refreshed_refresh_token.clone();
    let token_hits = Arc::new(Mutex::new(0usize));
    let token_hits_clone = Arc::clone(&token_hits);
    let token_server = Router::new().route(
        "/refreshToken",
        post(move |_request: Request| {
            let token_hits_inner = Arc::clone(&token_hits_clone);
            let access_token_inner = refreshed_access_token.clone();
            let refresh_token_inner = refreshed_refresh_token.clone();
            async move {
                *token_hits_inner.lock().expect("mutex should lock") += 1;
                Json(json!({
                    "accessToken": access_token_inner,
                    "refreshToken": refresh_token_inner,
                    "expiresIn": 3600,
                    "profileArn": "arn:aws:kiro:profile/manual-refresh"
                }))
            }
        }),
    );

    let seen_endpoint_id = Arc::new(Mutex::new(None::<String>));
    let seen_endpoint_id_clone = Arc::clone(&seen_endpoint_id);
    let scripted_sync_execution =
        move |plan: &ExecutionPlan| -> Result<aether_contracts::ExecutionResult, String> {
            *seen_endpoint_id_clone.lock().expect("mutex should lock") =
                Some(plan.endpoint_id.clone());
            Ok(aether_contracts::ExecutionResult {
                request_id: plan.request_id.clone(),
                candidate_id: None,
                status_code: 200,
                headers: std::collections::BTreeMap::new(),
                response_observation: None,
                body: Some(aether_contracts::ResponseBody {
                    json_body: Some(json!({
                        "subscriptionInfo": {
                            "subscriptionTitle": "KIRO PRO"
                        },
                        "usageBreakdownList": [{
                            "currentUsageWithPrecision": 2.0,
                            "usageLimitWithPrecision": 10.0,
                            "nextDateReset": 1_900_000_000u64
                        }],
                        "desktopUserInfo": {
                            "email": "kiro-refresh@example.com"
                        }
                    })),
                    body_bytes_b64: None,
                }),
                telemetry: None,
                error: None,
            })
        };

    let mut provider = sample_provider("provider-kiro-oauth-refresh", "kiro", 10);
    provider.provider_type = "kiro".to_string();
    let mut key = sample_key(
        "key-kiro-oauth-refresh",
        "provider-kiro-oauth-refresh",
        "claude:messages",
        "stale-kiro-access-token",
    );
    key.auth_type = "oauth".to_string();
    key.encrypted_auth_config = Some(seal_catalog_auth_config(
        "provider-kiro-oauth-refresh",
        "key-kiro-oauth-refresh",
        &json!({
            "provider_type": "kiro",
            "auth_method": "social",
            "refresh_token": "r".repeat(120),
            "machine_id": "123e4567-e89b-12d3-a456-426614174000",
            "kiro_version": "1.2.3",
            "expires_at": 1u64
        })
        .to_string(),
    ));

    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        initial_endpoint.into_iter().collect(),
        vec![key],
    ));

    let (token_url, token_handle) = start_server(token_server).await;
    let oauth_refresh =
        aether_provider_transport::LocalOAuthRefreshCoordinator::with_adapters_for_tests(vec![
            Arc::new(
                aether_provider_transport::kiro::KiroOAuthRefreshAdapter::default()
                    .with_refresh_base_urls(Some(token_url), None),
            )
                as Arc<dyn aether_provider_transport::oauth_refresh::LocalOAuthRefreshAdapter>,
        ]);
    let gateway = build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_execution_runtime_sync_override_for_tests(scripted_sync_execution)
            .with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_repository_for_tests(
                    provider_catalog_repository.clone(),
                )
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
            )
            .with_oauth_refresh_coordinator_for_tests(oauth_refresh),
    );
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!(
            "{gateway_url}/api/admin/provider-oauth/keys/key-kiro-oauth-refresh/refresh"
        ))
        .bearer_auth(test_admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["provider_type"], "kiro");
    assert_eq!(payload["has_refresh_token"], true);
    assert_eq!(payload["account_state_recheck_attempted"], true);
    assert_eq!(
        payload["account_state_recheck_error"],
        serde_json::Value::Null
    );
    assert!(
        *token_hits.lock().expect("mutex should lock") >= 1,
        "Kiro refresh endpoint should be called"
    );

    let endpoints = provider_catalog_repository
        .list_endpoints_by_provider_ids(&["provider-kiro-oauth-refresh".to_string()])
        .await
        .expect("endpoints should read");
    assert_eq!(endpoints.len(), 1);
    assert_eq!(endpoints[0].api_format, "claude:messages");
    assert_eq!(endpoints[0].base_url, "https://q.{region}.amazonaws.com");
    assert_eq!(endpoints[0].is_active, expected_endpoint_active);
    if let Some(expected_endpoint_id) = expected_endpoint_id {
        assert_eq!(endpoints[0].id, expected_endpoint_id);
    }
    assert_eq!(
        *seen_endpoint_id.lock().expect("mutex should lock"),
        Some(endpoints[0].id.clone())
    );

    let stored_key = provider_catalog_repository
        .list_keys_by_ids(&["key-kiro-oauth-refresh".to_string()])
        .await
        .expect("keys should load")
        .into_iter()
        .next()
        .expect("refreshed key should exist");
    let decrypted_api_key = decrypt_persisted_provider_api_key(&stored_key);
    assert_eq!(decrypted_api_key, expected_access_token);
    let decrypted_auth_config = decrypt_persisted_provider_auth_config(&stored_key);
    let auth_config: serde_json::Value =
        serde_json::from_str(&decrypted_auth_config).expect("auth config should parse");
    assert_eq!(auth_config["provider_type"], "kiro");
    assert_eq!(auth_config["refresh_token"], expected_refresh_token);

    gateway_handle.abort();
    token_handle.abort();
}
