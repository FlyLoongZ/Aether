use std::sync::OnceLock;

use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;

/// The key every credential fixture is sealed with and every fixture host is
/// configured for.
///
/// Fixtures on both sides of a round trip use this one value, so a seeded
/// ciphertext opens with the seed host's configured key.
pub(crate) const DEV_ENCRYPTION_KEY: &str = DEVELOPMENT_ENCRYPTION_KEY;

/// The key ring credential fixtures seal with when they have no `AppState`.
///
/// Sealing needs the same root key the state under test is configured with, and
/// the same record binding the production reader computes; this fixture is the
/// only place that key lives.
pub(crate) struct FixtureKeyRing;

impl aether_system_config::SecretKeyRing for FixtureKeyRing {
    fn encryption_key(&self) -> Option<&str> {
        Some(DEV_ENCRYPTION_KEY)
    }

    fn previous_encryption_key(&self) -> Option<&str> {
        None
    }
}

/// Seals a provider catalog API key the way an administrator's save would.
pub(crate) fn seal_catalog_api_key(provider_id: &str, key_id: &str, plaintext: &str) -> String {
    seal_catalog_credential(
        provider_id,
        key_id,
        aether_system_config::ProviderCatalogCredentialField::ApiKey,
        plaintext,
    )
}

/// Seals a provider catalog auth config the way an administrator's save would.
pub(crate) fn seal_catalog_auth_config(provider_id: &str, key_id: &str, plaintext: &str) -> String {
    seal_catalog_credential(
        provider_id,
        key_id,
        aether_system_config::ProviderCatalogCredentialField::AuthConfig,
        plaintext,
    )
}

/// Seals a payment-gateway merchant secret the way the admin save path does.
pub(crate) fn seal_payment_gateway_secret(
    provider: &str,
    endpoint_url: &str,
    merchant_id: &str,
    plaintext: &str,
) -> String {
    let binding =
        aether_system_config::PaymentGatewaySecretBinding::new(provider, endpoint_url, merchant_id)
            .expect("payment gateway secret binding should build");
    aether_system_config::seal_payment_gateway_secret(&FixtureKeyRing, &binding, plaintext)
        .expect("payment gateway secret should seal")
}

/// Seals every secret field of a provider-ops connector config.
///
/// `config` is a whole provider config object with plaintext credentials; the
/// secret fields under `provider_ops.connector.credentials` come back as
/// `aether-secret:v1` envelopes bound to the same provider, architecture, auth
/// type and destination the admin save path binds them to. `base_url` is the
/// destination the host resolves when the config carries no `base_url` of its
/// own, i.e. the provider's endpoint URL.
pub(crate) fn seal_provider_ops_config(
    provider_id: &str,
    base_url: Option<&str>,
    mut config: serde_json::Value,
) -> serde_json::Value {
    let Some(provider_ops) = config
        .get_mut("provider_ops")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return config;
    };
    let destination = provider_ops
        .get("base_url")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or(base_url)
        .expect("provider ops fixture should carry or supply a base URL");
    let binding = aether_system_config::provider_ops_credential_binding_from_config(
        provider_id,
        provider_ops,
        destination,
    )
    .expect("provider ops credential binding should build");
    let Some(credentials) = provider_ops
        .get_mut("connector")
        .and_then(serde_json::Value::as_object_mut)
        .and_then(|connector| connector.get_mut("credentials"))
        .and_then(serde_json::Value::as_object_mut)
    else {
        return config;
    };
    let fields: Vec<String> = credentials.keys().cloned().collect();
    for field in fields {
        let Some(plaintext) = credentials.get(&field).and_then(serde_json::Value::as_str) else {
            continue;
        };
        if !aether_system_config::provider_ops_credential_field_is_secret(&field) {
            continue;
        }
        let sealed = aether_system_config::seal_provider_ops_credential(
            &FixtureKeyRing,
            &binding,
            &field,
            plaintext,
        )
        .expect("provider ops credential should seal");
        credentials.insert(field, serde_json::Value::String(sealed));
    }
    config
}

fn seal_catalog_credential(
    provider_id: &str,
    key_id: &str,
    field: aether_system_config::ProviderCatalogCredentialField,
    plaintext: &str,
) -> String {
    aether_system_config::seal_provider_catalog_credential(
        &FixtureKeyRing,
        provider_id,
        key_id,
        field,
        plaintext,
    )
    .expect("provider catalog credential should seal")
}

/// The hex SHA-256 of a plaintext API key, as the API-key record stores it.
pub(crate) fn sha256_hex(value: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

/// Seals a user's own API key against the record fields the reader binds.
pub(crate) fn seal_auth_api_key(
    user_id: &str,
    api_key_id: &str,
    is_standalone: bool,
    plaintext: &str,
) -> String {
    let key_hash = sha256_hex(plaintext);
    aether_system_config::seal_auth_api_key_secret(
        &FixtureKeyRing,
        user_id,
        api_key_id,
        &key_hash,
        is_standalone,
        plaintext,
    )
    .expect("API-key secret should seal")
}

/// Fixed administrator identity seeded into every `AppState` under `cfg(test)`.
///
/// Admin route tests authenticate through the real local access-token path
/// instead of trusted identity headers, so they exercise the same authorization
/// and audit code as production.
pub(crate) const TEST_ADMIN_USER_ID: &str = "test-admin-user";
pub(crate) const TEST_ADMIN_SESSION_ID: &str = "test-admin-session";
pub(crate) const TEST_ADMIN_DEVICE_ID: &str = "test-admin-device";
pub(crate) const TEST_ADMIN_ALT_SESSION_ID: &str = "test-admin-session-alt";
pub(crate) const TEST_ADMIN_ALT_DEVICE_ID: &str = "test-admin-device-alt";
pub(crate) const TEST_ADMIN_EMAIL: &str = "test-admin@aether.invalid";
pub(crate) const TEST_ADMIN_CREATED_AT_RFC3339: &str = "2024-01-01T00:00:00+00:00";

/// Test-only fallback: the fixed administrator identity exists outside the
/// regular auth user/session stores so it never appears in user lists or
/// last-active-admin counts.
pub(crate) fn test_admin_user_record(
) -> aether_data_contracts::repository::users::StoredUserAuthRecord {
    let created_at = chrono::DateTime::parse_from_rfc3339(TEST_ADMIN_CREATED_AT_RFC3339)
        .expect("test admin created_at should parse")
        .with_timezone(&chrono::Utc);
    aether_data_contracts::repository::users::StoredUserAuthRecord::new(
        TEST_ADMIN_USER_ID.to_string(),
        Some(TEST_ADMIN_EMAIL.to_string()),
        true,
        "test-admin".to_string(),
        Some("test-admin-password-hash".to_string()),
        "admin".to_string(),
        "local".to_string(),
        true,
        false,
        Some(created_at),
        None,
    )
    .expect("test admin user should build")
}

#[cfg(test)]
pub(crate) fn test_admin_session_record(
    session_id: &str,
    device_id: &str,
) -> aether_gateway_data::state::StoredUserSessionRecord {
    let now = chrono::Utc::now();
    aether_gateway_data::state::StoredUserSessionRecord::new(
        session_id.to_string(),
        TEST_ADMIN_USER_ID.to_string(),
        device_id.to_string(),
        Some("test-admin".to_string()),
        format!("test-admin-refresh-hash-{session_id}"),
        None,
        None,
        Some(now),
        Some(now + chrono::Duration::days(1)),
        None,
        None,
        Some("127.0.0.1".to_string()),
        Some("test-admin".to_string()),
        Some(now),
        Some(now),
    )
    .expect("test admin session should build")
}

/// Stable access token for the test administrator.
pub(crate) fn test_admin_access_token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(|| {
        build_test_auth_token(
            "access",
            serde_json::Map::from_iter([
                ("user_id".to_string(), json!(TEST_ADMIN_USER_ID)),
                ("role".to_string(), json!("admin")),
                (
                    "created_at".to_string(),
                    json!(TEST_ADMIN_CREATED_AT_RFC3339),
                ),
                ("session_id".to_string(), json!(TEST_ADMIN_SESSION_ID)),
            ]),
            chrono::Utc::now() + chrono::Duration::days(1),
        )
    })
}

/// Second valid administrator session, used by tests that need a session
/// mismatch without falling back to unsigned identity headers.
pub(crate) fn test_admin_alt_access_token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(|| {
        build_test_auth_token(
            "access",
            serde_json::Map::from_iter([
                ("user_id".to_string(), json!(TEST_ADMIN_USER_ID)),
                ("role".to_string(), json!("admin")),
                (
                    "created_at".to_string(),
                    json!(TEST_ADMIN_CREATED_AT_RFC3339),
                ),
                ("session_id".to_string(), json!(TEST_ADMIN_ALT_SESSION_ID)),
            ]),
            chrono::Utc::now() + chrono::Duration::days(1),
        )
    })
}

/// Mint an access token for an existing test user and register a matching
/// session in the state's in-memory session store.
pub(crate) async fn issue_access_token_for_user(
    state: &crate::AppState,
    user: &aether_data_contracts::repository::users::StoredUserAuthRecord,
    device_id: &str,
) -> String {
    let session_id = format!("session-{}", user.id);
    let now = chrono::Utc::now();
    let session = aether_gateway_data::state::StoredUserSessionRecord::new(
        session_id.clone(),
        user.id.clone(),
        device_id.to_string(),
        Some("test".to_string()),
        format!("refresh-{session_id}"),
        None,
        None,
        Some(now),
        Some(now + chrono::Duration::days(1)),
        None,
        None,
        Some("127.0.0.1".to_string()),
        Some("test".to_string()),
        Some(now),
        Some(now),
    )
    .expect("test user session should build");
    if let Some(store) = state.auth_session_store.as_ref() {
        store
            .lock()
            .expect("auth session store should lock")
            .insert(format!("{}:{session_id}", user.id), session);
    }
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
        now + chrono::Duration::hours(12),
    )
}

/// Credential-only gateway state for fixtures that just seal or open a
/// provider secret. Avoids repeating the five-line AppState::new() chain in
/// every module that needs a key.
pub(crate) fn development_credential_fixture_state() -> crate::AppState {
    crate::AppState::new()
        .expect("credential fixture state should build")
        .with_data_state_for_tests(
            aether_gateway_data::GatewayDataState::disabled()
                .with_encryption_key_for_tests(aether_crypto::DEVELOPMENT_ENCRYPTION_KEY),
        )
}

pub(crate) fn credential_fixture_state() -> crate::AppState {
    crate::AppState::new()
        .expect("credential fixture state should build")
        .with_data_state_for_tests(
            aether_gateway_data::GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
        )
}

#[test]
fn credential_fixture_seals_with_the_state_key() {
    let sealed = seal_catalog_api_key("provider-1", "key-1", "fixture-round-trip");
    assert!(aether_crypto::SecretKey::matches_envelope(&sealed));
    assert_eq!(
        aether_system_config::open_provider_catalog_credential(
            &FixtureKeyRing,
            "provider-1",
            "key-1",
            aether_system_config::ProviderCatalogCredentialField::ApiKey,
            &sealed,
        )
        .expect("fixture credential should open")
        .plaintext,
        "fixture-round-trip"
    );
}
use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow;
use aether_data_contracts::repository::candidates::{
    RequestCandidateStatus, StoredRequestCandidate,
};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use chrono::{DateTime, Utc};
use serde_json::json;

/// These fixtures spell request-candidate instants in epoch seconds.
pub(crate) fn ts(secs: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(secs, 0).expect("test instant should be representable")
}

pub(crate) fn test_auth_secret() -> String {
    std::env::var("JWT_SECRET_KEY")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "aether-rust-test-jwt-secret-32-bytes-minimum".to_string())
}

fn test_base64url_encode(bytes: &[u8]) -> String {
    use base64::Engine as _;

    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn build_test_auth_token(
    token_type: &str,
    mut payload: serde_json::Map<String, serde_json::Value>,
    expires_at: chrono::DateTime<chrono::Utc>,
) -> String {
    use hmac::{KeyInit, Mac};

    let header = json!({ "alg": "HS256", "typ": "JWT" });
    payload.insert("exp".to_string(), json!(expires_at.timestamp()));
    payload.insert("type".to_string(), json!(token_type));
    let header_segment = test_base64url_encode(
        serde_json::to_vec(&header)
            .expect("jwt header should serialize")
            .as_slice(),
    );
    let payload_segment = test_base64url_encode(
        serde_json::to_vec(&payload)
            .expect("jwt payload should serialize")
            .as_slice(),
    );
    let signing_input = format!("{header_segment}.{payload_segment}");
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(test_auth_secret().as_bytes())
        .expect("jwt secret should build");
    mac.update(signing_input.as_bytes());
    let signature = mac.finalize().into_bytes();
    format!(
        "{header_segment}.{payload_segment}.{}",
        test_base64url_encode(signature.as_slice())
    )
}

pub(crate) fn sample_auth_snapshot(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    crate::tests::support::sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["openai"]),
        serde_json::json!(["openai:chat"]),
        serde_json::json!(["gpt-5"]),
    )
}

pub(crate) fn sample_auth_snapshot_with(
    api_key_id: &str,
    user_id: &str,
    username: &str,
    email: &str,
    allowed_providers: serde_json::Value,
    allowed_api_formats: serde_json::Value,
    allowed_models: serde_json::Value,
) -> StoredAuthApiKeySnapshot {
    StoredAuthApiKeySnapshot::new(
        user_id.to_string(),
        username.to_string(),
        Some(email.to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        Some(allowed_providers.clone()),
        Some(allowed_api_formats.clone()),
        Some(allowed_models.clone()),
        api_key_id.to_string(),
        Some("default".to_string()),
        true,
        false,
        false,
        Some(60),
        Some(5),
        Some(ts(4_102_444_800)),
        Some(allowed_providers),
        Some(allowed_api_formats),
        Some(allowed_models),
    )
    .expect("auth snapshot should build")
}

pub(crate) fn sample_auth_snapshot_openai_gemini(
    api_key_id: &str,
    user_id: &str,
) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        json!(["openai", "gemini"]),
        json!(["openai:chat"]),
        json!(["gpt-5"]),
    )
}

pub(crate) fn sample_auth_snapshot_kiro(
    api_key_id: &str,
    user_id: &str,
) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        json!(["claude", "kiro"]),
        json!(["claude:messages"]),
        json!(["claude-sonnet-4"]),
    )
}

pub(crate) fn sample_auth_snapshot_claude(
    api_key_id: &str,
    user_id: &str,
) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        json!(["claude"]),
        json!(["claude:messages"]),
        json!(["claude-sonnet-4-5"]),
    )
}

pub(crate) fn sample_currently_usable_auth_snapshot(
    api_key_id: &str,
    user_id: &str,
) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot(api_key_id, user_id)
}

pub(crate) fn sample_provider(
    id: &str,
    name: &str,
    priority: i32,
) -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        id.to_string(),
        name.to_string(),
        Some("https://example.com".to_string()),
        "custom".to_string(),
    )
    .expect("provider should build")
    .with_routing_fields(priority)
}

pub(crate) fn sample_endpoint(
    id: &str,
    provider_id: &str,
    api_format: &str,
    base_url: &str,
) -> StoredProviderCatalogEndpoint {
    sample_endpoint_with_health_score(id, provider_id, api_format, base_url, None)
}

pub(crate) fn sample_endpoint_with_health_score(
    id: &str,
    provider_id: &str,
    api_format: &str,
    base_url: &str,
    health_score: Option<f64>,
) -> StoredProviderCatalogEndpoint {
    let endpoint = StoredProviderCatalogEndpoint::new(
        id.to_string(),
        provider_id.to_string(),
        api_format.to_string(),
        None,
        None,
        true,
    )
    .expect("endpoint should build");
    let endpoint = match health_score {
        Some(health_score) => endpoint.with_health_score(health_score),
        None => endpoint,
    };
    endpoint
        .with_transport_fields(
            base_url.to_string(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("endpoint transport should build")
}

pub(crate) fn sample_key(
    id: &str,
    provider_id: &str,
    api_format: &str,
    secret: &str,
) -> StoredProviderCatalogKey {
    let encrypted_api_key = seal_catalog_api_key(provider_id, id, secret);
    StoredProviderCatalogKey::new(
        id.to_string(),
        provider_id.to_string(),
        "default".to_string(),
        "api_key".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(json!([api_format])),
        encrypted_api_key,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .expect("key transport should build")
}

pub(crate) fn sample_request_candidate(
    id: &str,
    request_id: &str,
    endpoint_id: &str,
    status: RequestCandidateStatus,
    created_at_unix_secs: i64,
    finished_at_unix_secs: Option<i64>,
) -> StoredRequestCandidate {
    let created_at = ts(created_at_unix_secs);
    let finished_at = finished_at_unix_secs.map(ts);
    StoredRequestCandidate::new(
        id.to_string(),
        request_id.to_string(),
        Some("user-1".to_string()),
        Some("api-key-1".to_string()),
        Some("alice".to_string()),
        Some("default".to_string()),
        0,
        0,
        Some("provider-1".to_string()),
        Some(endpoint_id.to_string()),
        Some("key-1".to_string()),
        status,
        None,
        false,
        Some(200),
        matches!(status, RequestCandidateStatus::Failed).then_some("rate_limit".to_string()),
        None,
        Some(120),
        Some(1),
        None,
        None,
        created_at,
        Some(created_at),
        finished_at,
    )
    .expect("request candidate should build")
}

/// Read a nested JSON string field, returning an empty string when absent.
///
/// Test fixtures used to spell out the full `payload.get(..).and_then(..)
/// .unwrap_or_default().to_string()` chain for every observed field.
pub(crate) fn payload_string(payload: &serde_json::Value, path: &[&str]) -> String {
    let mut cursor = payload;
    for key in path {
        let Some(next) = cursor.get(*key) else {
            return String::new();
        };
        cursor = next;
    }
    cursor.as_str().unwrap_or_default().to_string()
}

/// Read a header as UTF-8, returning an empty string when absent or invalid.
pub(crate) fn header_string(
    headers: &http::HeaderMap,
    name: impl http::header::AsHeaderName,
) -> String {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

/// Minimal candidate-selection row shaped like the rows the scheduler consumes.
///
/// Every ai_execute suite previously hand-wrote a 30-field literal that only
/// differed in the provider/key/model identity and API format. The suffix keeps
/// ids readable per suite (`provider-<suffix>`, `endpoint-<suffix>`, ...).
pub(crate) struct CandidateRowSpec<'a> {
    pub id_suffix: &'a str,
    pub provider_name: &'a str,
    pub provider_type: &'a str,
    pub api_format: &'a str,
    pub api_family: &'a str,
    pub endpoint_kind: Option<&'a str>,
    pub key_name: &'a str,
    pub key_auth_type: &'a str,
    pub global_model_name: &'a str,
    pub upstream_model: &'a str,
}

pub(crate) fn minimal_candidate_row(
    spec: &CandidateRowSpec<'_>,
) -> aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow {
    use aether_data_contracts::repository::candidate_selection::StoredProviderModelMapping;

    let id = |prefix: &str| format!("{prefix}-{}", spec.id_suffix);
    let mut global_priority = serde_json::Map::new();
    global_priority.insert(spec.api_format.to_string(), serde_json::json!(1));

    aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow {
        provider_id: id("provider"),
        provider_name: spec.provider_name.to_string(),
        provider_type: spec.provider_type.to_string(),
        provider_priority: 10,
        provider_is_active: true,
        endpoint_id: id("endpoint"),
        endpoint_api_format: spec.api_format.to_string(),
        endpoint_api_family: Some(spec.api_family.to_string()),
        endpoint_kind: spec.endpoint_kind.map(str::to_string),
        endpoint_is_active: true,
        key_id: id("key"),
        key_name: spec.key_name.to_string(),
        key_auth_type: spec.key_auth_type.to_string(),
        key_is_active: true,
        key_api_formats: Some(vec![spec.api_format.to_string()]),
        key_allowed_models: None,
        key_capabilities: None,
        key_internal_priority: 5,
        key_global_priority_by_format: Some(serde_json::Value::Object(global_priority)),
        model_id: id("model"),
        global_model_id: id("global-model"),
        global_model_name: spec.global_model_name.to_string(),
        global_model_mappings: None,
        global_model_supports_streaming: Some(true),
        model_provider_model_name: spec.upstream_model.to_string(),
        model_provider_model_mappings: Some(vec![StoredProviderModelMapping {
            name: spec.upstream_model.to_string(),
            priority: 1,
            api_formats: Some(vec![spec.api_format.to_string()]),
            endpoint_ids: None,
            operations: None,
        }]),
        model_supports_streaming: Some(true),
        model_is_active: true,
        model_is_available: true,
    }
}

/// Provider catalog key shaped like the seeded keys the scheduler resolves.
pub(crate) struct CatalogKeySpec<'a> {
    pub id_suffix: &'a str,
    pub key_name: &'a str,
    pub auth_type: &'a str,
    pub api_format: &'a str,
    pub secret: &'a str,
}

pub(crate) fn provider_catalog_key(spec: &CatalogKeySpec<'_>) -> StoredProviderCatalogKey {
    let mut priority = serde_json::Map::new();
    priority.insert(spec.api_format.to_string(), serde_json::json!(1));
    let encrypted_api_key = seal_catalog_api_key(
        &format!("provider-{}", spec.id_suffix),
        &format!("key-{}", spec.id_suffix),
        spec.secret,
    );

    StoredProviderCatalogKey::new(
        format!("key-{}", spec.id_suffix),
        format!("provider-{}", spec.id_suffix),
        spec.key_name.to_string(),
        spec.auth_type.to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(serde_json::json!([spec.api_format])),
        encrypted_api_key,
        None,
        None,
        Some(serde_json::Value::Object(priority)),
        None,
        None,
        None,
        None,
    )
    .expect("key transport should build")
}

// --- AWS EventStream framing shared by the Kiro protocol tests ---
//
// The same ~80 lines of binary frame encoding used to be copied into five
// gateway test modules; keeping one copy means a framing bug is fixed once.

pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = if crc & 1 == 1 { 0xedb8_8320 } else { 0 };
            crc = (crc >> 1) ^ mask;
        }
    }
    !crc
}

pub(crate) fn encode_string_header(name: &str, value: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(name.len() as u8);
    out.extend_from_slice(name.as_bytes());
    out.push(7);
    out.extend_from_slice(&(value.len() as u16).to_be_bytes());
    out.extend_from_slice(value.as_bytes());
    out
}

pub(crate) fn encode_frame(headers: Vec<u8>, payload: Vec<u8>) -> Vec<u8> {
    let total_len = 12 + headers.len() + payload.len() + 4;
    let header_len = headers.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&(total_len as u32).to_be_bytes());
    out.extend_from_slice(&(header_len as u32).to_be_bytes());
    let prelude_crc = crc32(&out[..8]);
    out.extend_from_slice(&prelude_crc.to_be_bytes());
    out.extend_from_slice(&headers);
    out.extend_from_slice(&payload);
    let message_crc = crc32(&out);
    out.extend_from_slice(&message_crc.to_be_bytes());
    out
}

pub(crate) fn encode_event_frame(
    message_type: &str,
    event_type: Option<&str>,
    payload: serde_json::Value,
) -> Vec<u8> {
    let mut headers = encode_string_header(":message-type", message_type);
    if let Some(event_type) = event_type {
        headers.extend_from_slice(&encode_string_header(":event-type", event_type));
    }
    let payload = serde_json::to_vec(&payload).expect("payload should encode");
    encode_frame(headers, payload)
}

pub(crate) fn encode_kiro_event_frame(event_type: &str, payload: serde_json::Value) -> Vec<u8> {
    encode_event_frame("event", Some(event_type), payload)
}

pub(crate) fn encode_kiro_exception_frame(exception_type: &str) -> Vec<u8> {
    let mut headers = encode_string_header(":message-type", "exception");
    headers.extend_from_slice(&encode_string_header(":exception-type", exception_type));
    encode_frame(headers, Vec::new())
}

pub(crate) fn encode_kiro_error_frame(error_code: &str) -> Vec<u8> {
    let mut headers = encode_string_header(":message-type", "error");
    headers.extend_from_slice(&encode_string_header(":error-code", error_code));
    encode_frame(headers, Vec::new())
}

/// Shared fixture spec for the `sample_local_openai_*` sets.
pub(crate) struct LocalOpenAiSpec<'a> {
    pub id_suffix: &'a str,
    pub provider_name: &'a str,
    pub provider_priority: i32,
    pub secret: &'a str,
}

pub(crate) fn local_openai_auth_snapshot(
    api_key_id: &str,
    user_id: &str,
) -> StoredAuthApiKeySnapshot {
    StoredAuthApiKeySnapshot::new(
        user_id.to_string(),
        "alice".to_string(),
        Some("alice@example.com".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        Some(serde_json::json!(["openai"])),
        Some(serde_json::json!(["openai:chat"])),
        Some(serde_json::json!(["gpt-5"])),
        api_key_id.to_string(),
        Some("default".to_string()),
        true,
        false,
        false,
        Some(60),
        Some(5),
        Some(ts(4_102_444_800)),
        Some(serde_json::json!(["openai"])),
        Some(serde_json::json!(["openai:chat"])),
        Some(serde_json::json!(["gpt-5"])),
    )
    .expect("auth snapshot should build")
}

pub(crate) fn local_openai_candidate_row(
    spec: &LocalOpenAiSpec<'_>,
) -> StoredMinimalCandidateSelectionRow {
    use aether_data_contracts::repository::candidate_selection::StoredProviderModelMapping;

    let id = |prefix: &str| format!("{prefix}-{}", spec.id_suffix);
    StoredMinimalCandidateSelectionRow {
        provider_id: id("provider"),
        provider_name: spec.provider_name.to_string(),
        provider_type: "custom".to_string(),
        provider_priority: 10,
        provider_is_active: true,
        endpoint_id: id("endpoint"),
        endpoint_api_format: "openai:chat".to_string(),
        endpoint_api_family: Some("openai".to_string()),
        endpoint_kind: Some("chat".to_string()),
        endpoint_is_active: true,
        key_id: id("key"),
        key_name: "prod".to_string(),
        key_auth_type: "api_key".to_string(),
        key_is_active: true,
        key_api_formats: Some(vec!["openai:chat".to_string()]),
        key_allowed_models: None,
        key_capabilities: None,
        key_internal_priority: 5,
        key_global_priority_by_format: Some(serde_json::json!({"openai:chat": 1})),
        model_id: id("model"),
        global_model_id: id("global-model"),
        global_model_name: "gpt-5".to_string(),
        global_model_mappings: None,
        global_model_supports_streaming: Some(true),
        model_provider_model_name: "gpt-5-upstream".to_string(),
        model_provider_model_mappings: Some(vec![StoredProviderModelMapping {
            name: "gpt-5-upstream".to_string(),
            priority: 1,
            api_formats: Some(vec!["openai:chat".to_string()]),
            endpoint_ids: None,
            operations: None,
        }]),
        model_supports_streaming: Some(true),
        model_is_active: true,
        model_is_available: true,
    }
}

pub(crate) fn local_openai_provider(spec: &LocalOpenAiSpec<'_>) -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        format!("provider-{}", spec.id_suffix),
        spec.provider_name.to_string(),
        Some("https://example.com".to_string()),
        "custom".to_string(),
    )
    .expect("provider should build")
    .with_transport_fields(
        true,
        false,
        false,
        None,
        Some(spec.provider_priority),
        None,
        Some(20.0),
        None,
        None,
    )
}

pub(crate) fn local_openai_endpoint(
    spec: &LocalOpenAiSpec<'_>,
    base_url: &str,
) -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        format!("endpoint-{}", spec.id_suffix),
        format!("provider-{}", spec.id_suffix),
        "openai:chat".to_string(),
        Some("openai".to_string()),
        Some("chat".to_string()),
        true,
    )
    .expect("endpoint should build")
    .with_transport_fields(
        base_url.to_string(),
        None,
        None,
        Some(spec.provider_priority),
        None,
        None,
        None,
        None,
    )
    .expect("endpoint transport should build")
}

pub(crate) fn local_openai_key(spec: &LocalOpenAiSpec<'_>) -> StoredProviderCatalogKey {
    let encrypted_api_key = seal_catalog_api_key(
        &format!("provider-{}", spec.id_suffix),
        &format!("key-{}", spec.id_suffix),
        spec.secret,
    );
    StoredProviderCatalogKey::new(
        format!("key-{}", spec.id_suffix),
        format!("provider-{}", spec.id_suffix),
        "prod".to_string(),
        "api_key".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(serde_json::json!(["openai:chat"])),
        encrypted_api_key,
        None,
        None,
        Some(serde_json::json!({"openai:chat": 1})),
        None,
        None,
        None,
        None,
    )
    .expect("key transport should build")
}
