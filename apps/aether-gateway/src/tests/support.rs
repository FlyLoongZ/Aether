//! Gateway-local credential fixtures.
//!
//! The app-independent fixtures live in `aether-gateway-fixtures`; this module
//! keeps only the helpers that need `AppState` and re-exports the rest so test
//! paths stay `crate::tests::support::…`.

use chrono::{Duration, Utc};
use serde_json::json;

pub(crate) use aether_gateway_fixtures::*;

/// Mint an access token for an existing test user and register a matching
/// session in the state's in-memory session store.
pub(crate) async fn issue_access_token_for_user(
    state: &crate::AppState,
    user: &aether_data_contracts::repository::users::StoredUserAuthRecord,
    device_id: &str,
) -> String {
    let session_id = format!("session-{}", user.id);
    let now = Utc::now();
    let session = aether_gateway_data::state::StoredUserSessionRecord::new(
        session_id.clone(),
        user.id.clone(),
        device_id.to_string(),
        Some("test".to_string()),
        format!("refresh-{session_id}"),
        None,
        None,
        Some(now),
        Some(now + Duration::days(1)),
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
        now + Duration::hours(12),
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
