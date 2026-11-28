//! Fixtures shared by the migrated control admin-models, admin-system, misc and
//! proxy integration scenarios.
//!
//! The gateway's own `tests::control` suites lived inside the app, so they could
//! rely on the `#[cfg(test)]` administrator identity and on private `AppState`
//! helpers. An integration build has neither: the fixed administrator user and
//! session are seeded into the data layer where the production admin gate reads
//! them, and every scenario authenticates through the real local access-token
//! path.
//!
//! The shared fixtures from the earlier control batches are reused verbatim via
//! [`control_support`]; this module only adds the helpers those batches did not
//! need (admin models, LDAP config, OAuth provider config, issued sessions, the
//! external-models source override).

#![allow(dead_code)] // every integration target links only part of this module
#![allow(unused_imports)]

use std::sync::{Arc, Mutex};

use aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig;
use aether_data_contracts::repository::global_models::{
    StoredAdminGlobalModel, StoredAdminProviderModel,
};
use aether_data_contracts::repository::proxy_nodes::StoredProxyNode;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserSessionRecord};
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_gateway_data::GatewayDataState;
use chrono::{DateTime, Utc};
use serde_json::json;

#[path = "../control_support/mod.rs"]
pub mod control_support;

pub use control_support::*;

pub use aether_gateway::{build_router_with_state, AppState};
pub use aether_gateway_fixtures::{
    build_test_auth_token, sample_currently_usable_auth_snapshot, seal_auth_api_key,
    seal_catalog_api_key, seal_catalog_auth_config, seal_provider_ops_config, sha256_hex,
    test_admin_access_token, FixtureKeyRing, DEV_ENCRYPTION_KEY, TEST_ADMIN_DEVICE_ID,
    TEST_ADMIN_SESSION_ID,
};

/// The in-memory repositories the migrated scenarios build data states from.
pub use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
pub use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;

/// The distributed lease that serialises the external-models proxy-selector
/// `PUT`. Public in `aether-admin-model`; mirrored here because the integration
/// target does not depend on that crate directly.
pub const ADMIN_EXTERNAL_MODELS_CONFIG_MUTATION_LOCK_KEY: &str =
    "admin:external_models_proxy_node_config:mutation";

/// The environment variable the external-models catalogue reads its source URL
/// from (`AETHER_GATEWAY_EXTERNAL_MODELS_URL`).
pub const ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV: &str = "AETHER_GATEWAY_EXTERNAL_MODELS_URL";

/// Serialises the process-wide source-URL override across the tests of one
/// integration target, mirroring the app's test-only guard.
pub struct ExternalModelsSourceUrlGuard {
    previous: Option<String>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for ExternalModelsSourceUrlGuard {
    fn drop(&mut self) {
        match self.previous.take() {
            Some(previous) => std::env::set_var(ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV, previous),
            None => std::env::remove_var(ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV),
        }
    }
}

/// Point the external-models catalogue at an in-process stub for this test.
pub fn set_external_models_source_url_for_tests(value: &str) -> ExternalModelsSourceUrlGuard {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    let lock = LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let previous = std::env::var(ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV).ok();
    std::env::set_var(ADMIN_EXTERNAL_MODELS_SOURCE_URL_ENV, value);
    ExternalModelsSourceUrlGuard {
        previous,
        _lock: lock,
    }
}

/// Adapter that keeps the migrated bodies' `with_data_state_for_tests` spelling
/// while routing through the public testkit builder.
///
/// Every scenario authenticates with the fixture administrator, so the data
/// state must expose the fixed user/session through the production admin gate.
/// Scenarios that already install a user reader are responsible for seeding the
/// administrator into it (see [`control_user_repository_with_sessions`]).
pub trait AppStateTestkitFixtureExt {
    fn with_data_state_for_tests(self, data_state: GatewayDataState) -> Self;
}

impl AppStateTestkitFixtureExt for AppState {
    fn with_data_state_for_tests(self, data_state: GatewayDataState) -> Self {
        let data_state = data_state.with_encryption_key_for_tests(DEV_ENCRYPTION_KEY);
        let data_state = if data_state.has_user_reader() {
            data_state
        } else {
            data_state.with_user_reader(control_user_repository(Vec::<StoredUserAuthRecord>::new()))
        };
        self.with_data_state_for_testkit(data_state)
    }
}

/// Build a gateway whose data layer exposes the fixed administrator plus a
/// freshly issued local admin session for `client_device_id`.
///
/// The app's `issue_test_admin_access_token` created the user and session in the
/// `cfg(test)` auth store; an integration build seeds the same records into the
/// data layer before the state is frozen.
pub fn admin_state_with_issued_access_token(
    data_state: GatewayDataState,
    client_device_id: &str,
) -> (AppState, String) {
    admin_state_with_issued_access_token_for_role(data_state, client_device_id, "admin")
}

/// [`admin_state_with_issued_access_token`] for an explicit role (e.g.
/// `audit_admin` for the management-token permission scenarios).
pub fn admin_state_with_issued_access_token_for_role(
    data_state: GatewayDataState,
    client_device_id: &str,
    role: &str,
) -> (AppState, String) {
    ensure_test_jwt_secret();
    let now = Utc::now();
    let user = StoredUserAuthRecord::new(
        format!("test-issued-{role}-user"),
        Some(format!("issued-{role}@example.com")),
        true,
        format!("issued_{role}"),
        Some("hash".to_string()),
        role.to_string(),
        "local".to_string(),
        true,
        false,
        Some(now),
        Some(now),
    )
    .expect("issued admin user should build");
    let (session, token) = admin_session_and_token(
        &user,
        &format!("session-issued-{role}"),
        client_device_id,
        now,
    );
    let data_state = data_state.with_user_reader(control_user_repository_with_sessions(
        vec![user],
        vec![session],
    ));
    (
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(data_state),
        token,
    )
}

/// Read a system-config value straight from the data layer.
///
/// The app's `AppState::read_system_config_json_value` is `pub(crate)`; an
/// integration build reads the same repository value the route writes.
pub async fn read_system_config_value(state: &AppState, key: &str) -> Option<serde_json::Value> {
    state
        .data_state_for_testkit()
        .find_system_config_value(key)
        .await
        .expect("system config value should read")
}

/// Provider catalog key sealed with the provider/key-bound v2 envelope the
/// production writer uses.
pub fn sample_bound_key(
    id: &str,
    provider_id: &str,
    api_format: &str,
    secret: &str,
) -> aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey {
    let mut key = sample_key(id, provider_id, api_format, secret);
    key.encrypted_api_key = Some(seal_catalog_api_key(provider_id, id, secret));
    key
}

/// Seal an auth-config fixture with the provider/key-bound v2 envelope.
pub fn sample_bound_auth_config(provider_id: &str, key_id: &str, plaintext: &str) -> String {
    seal_catalog_auth_config(provider_id, key_id, plaintext)
}

/// An administrator-shaped global model row.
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

/// A provider-model row bound to an administrator global model.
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

/// LDAP module config shaped like the admin save path stores it.
pub fn sample_ldap_module_config() -> StoredLdapModuleConfig {
    StoredLdapModuleConfig {
        server_url: "ldaps://ldap.example.com".to_string(),
        bind_dn: "cn=admin,dc=example,dc=com".to_string(),
        bind_password_encrypted: Some("encrypted-password".to_string()),
        base_dn: "dc=example,dc=com".to_string(),
        user_search_filter: Some("(uid={username})".to_string()),
        username_attr: Some("uid".to_string()),
        email_attr: Some("mail".to_string()),
        display_name_attr: Some("displayName".to_string()),
        is_enabled: true,
        is_exclusive: false,
        use_starttls: true,
        connect_timeout: Some(10),
    }
}

/// OAuth provider config with its client secret sealed against its own
/// destination, the way production stores it.
pub fn sample_oauth_provider_config(
    provider_type: &str,
) -> aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig {
    let mut provider =
        aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig::new(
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

fn oauth_provider_upsert(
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

/// Request-candidate fixture used by the key-RPM routes.
pub fn sample_recent_key_rpm_candidate(
    id: &str,
    request_id: &str,
    endpoint_id: &str,
    key_id: &str,
    now_unix_secs: i64,
    concurrent_requests: i32,
) -> aether_data_contracts::repository::candidates::StoredRequestCandidate {
    use aether_data_contracts::repository::candidates::{
        RequestCandidateStatus, StoredRequestCandidate,
    };
    fn ts_ms(ms: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp_millis(ms).expect("test timestamp should be in range")
    }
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
        Some(key_id.to_string()),
        RequestCandidateStatus::Success,
        None,
        false,
        Some(200),
        None,
        None,
        Some(120),
        Some(concurrent_requests),
        None,
        None,
        ts_ms((now_unix_secs - 10) * 1_000),
        Some(ts_ms((now_unix_secs - 10) * 1_000)),
        Some(ts_ms((now_unix_secs - 8) * 1_000)),
    )
    .expect("request candidate should build")
}
