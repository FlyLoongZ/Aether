//! The masking tests for `monitoring/cache_payloads.rs`.
//!
//! They did not move with the code they cover: both open a real secret through
//! the host's key ring, so they need `AppState`. `AppState::new()` already
//! carries the development fernet key, which is why `crate::tests::DEV_FERNET_KEY`
//! is a valid fixture here.

use crate::admin_api::AdminAppState;
use crate::tests::DEV_FERNET_KEY;
use crate::AppState;
use aether_admin_observability::monitoring::cache_payloads::{
    admin_monitoring_masked_provider_key_prefix, admin_monitoring_masked_user_api_key_prefix,
};
use aether_crypto::encrypt_python_fernet_plaintext;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use sha2::{Digest, Sha256};

#[test]
fn monitoring_labels_agent_identity_instead_of_oauth_token() {
    let app = AppState::new().expect("gateway should build");
    let state = AdminAppState::new(&app);
    let encrypted_placeholder = encrypt_python_fernet_plaintext(DEV_FERNET_KEY, "__placeholder__")
        .expect("placeholder should encrypt");
    let encrypted_auth_config = encrypt_python_fernet_plaintext(
        DEV_FERNET_KEY,
        r#"{"auth_mode":"agentIdentity","agent_runtime_id":"runtime-1","agent_private_key":"base64-private-key","task_id":"task-1"}"#,
    )
    .expect("auth config should encrypt");
    let key = StoredProviderCatalogKey::new(
        "key-agent".to_string(),
        "provider-codex".to_string(),
        "agent".to_string(),
        "oauth".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        None,
        encrypted_placeholder,
        Some(encrypted_auth_config),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .expect("transport should build");

    assert_eq!(
        admin_monitoring_masked_provider_key_prefix(&state, &key, "codex").as_deref(),
        Some("[Agent Identity]")
    );
}

#[test]
fn monitoring_never_exposes_complete_short_credentials() {
    let app = AppState::new().expect("gateway should build");
    let state = AdminAppState::new(&app);
    let plaintext = "short-key";
    let ciphertext =
        encrypt_python_fernet_plaintext(DEV_FERNET_KEY, plaintext).expect("secret should encrypt");
    let mut hasher = Sha256::new();
    hasher.update(plaintext.as_bytes());
    let record = aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord::new(
        "owner-1".to_string(),
        "key-1".to_string(),
        hex::encode(hasher.finalize()),
        Some(ciphertext),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        true,
        None,
        false,
        0,
        0,
        0.0,
        false,
    )
    .expect("API-key record should build");

    let masked = admin_monitoring_masked_user_api_key_prefix(&state, &record)
        .expect("secret should decrypt");
    assert_ne!(masked, plaintext);
    assert!(!masked.contains(plaintext));
}
