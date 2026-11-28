//! Gateway-local credential fixtures.
//!
//! The app-independent fixtures live in `aether-gateway-fixtures`; this module
//! keeps only the helpers that need `AppState` and re-exports the rest so test
//! paths stay `crate::tests::support::…`.


pub(crate) use aether_gateway_fixtures::*;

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
