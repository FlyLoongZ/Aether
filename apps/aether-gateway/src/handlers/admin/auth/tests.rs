//! The two family tests that have to stay in the app.
//!
//! Both drive `compensate_standalone_api_key_creation` and need a fresh `AppState`
//! whose in-memory wallet store and auth API-key repository are seeded;
//! `with_auth_wallets_for_tests` and
//! `GatewayDataState::with_auth_api_key_repository_for_tests` exist only here. That
//! is also why the three wallet operations this compensation path calls are
//! `AuthHost` methods rather than data-layer forwards.

use std::sync::Arc;

use aether_data_contracts::repository::auth::{
    AuthApiKeyReadRepository, AuthApiKeyWriteRepository, CreateStandaloneApiKeyRecord,
};
use aether_data_contracts::repository::wallet::{StoredWalletSnapshot, WalletLookupKey};
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;

use crate::admin_api::AdminAppState;
use crate::state::AppState;
use aether_gateway_data::GatewayDataState;

async fn seed_standalone_key(repository: &InMemoryAuthApiKeySnapshotRepository, api_key_id: &str) {
    repository
        .create_standalone_api_key(CreateStandaloneApiKeyRecord {
            user_id: "admin-user".to_string(),
            api_key_id: api_key_id.to_string(),
            key_hash: format!("hash-{api_key_id}"),
            key_encrypted: None,
            name: Some("test-key".to_string()),
            allowed_providers: None,
            allowed_api_formats: None,
            allowed_models: None,
            ip_rules: None,
            rate_limit: None,
            concurrent_limit: None,
            force_capabilities: None,
            is_active: true,
            expires_at_unix_secs: None,
            auto_delete_on_expiry: false,
            total_requests: 0,
            total_tokens: 0,
            total_cost_usd: 0.0,
        })
        .await
        .expect("key creation should succeed")
        .expect("key should be returned");
}

/// Fixtures spell instants as epoch seconds because that is how they read as
/// data; the fields they build hold real instants.
fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
        .expect("test timestamp should be in range")
}

fn wallet_for_key(api_key_id: &str, balance: f64) -> StoredWalletSnapshot {
    StoredWalletSnapshot::new(
        format!("wallet-{api_key_id}"),
        None,
        Some(api_key_id.to_string()),
        balance,
        0.0,
        "finite".to_string(),
        "USD".to_string(),
        "active".to_string(),
        if balance > 0.0 { balance } else { 0.0 },
        0.0,
        0.0,
        0.0,
        ts(1),
    )
    .expect("wallet should build")
}

#[tokio::test]
async fn standalone_key_compensation_removes_unreferenced_wallet_and_key() {
    let api_key_id = "compensate-key";
    let repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::default());
    seed_standalone_key(&repository, api_key_id).await;
    let wallet = wallet_for_key(api_key_id, 0.0);
    let state = AppState::new()
        .expect("state should build")
        .with_auth_wallets_for_tests([wallet])
        .with_data_state_for_tests(GatewayDataState::with_auth_api_key_repository_for_tests(
            Arc::clone(&repository),
        ));
    let admin_state = AdminAppState::new(&state);

    aether_admin_auth::compensate_standalone_api_key_creation(&admin_state, api_key_id)
        .await
        .expect("compensation should succeed");

    assert!(state
        .find_wallet(WalletLookupKey::ApiKeyId(api_key_id))
        .await
        .expect("wallet lookup should succeed")
        .is_none());
    assert!(repository
        .find_export_standalone_api_key_by_id(api_key_id)
        .await
        .expect("key lookup should succeed")
        .is_none());
}

#[tokio::test]
async fn standalone_key_compensation_preserves_funded_wallet_and_key() {
    let api_key_id = "funded-compensate-key";
    let repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::default());
    seed_standalone_key(&repository, api_key_id).await;
    let wallet = wallet_for_key(api_key_id, 5.0);
    let state = AppState::new()
        .expect("state should build")
        .with_auth_wallets_for_tests([wallet])
        .with_data_state_for_tests(GatewayDataState::with_auth_api_key_repository_for_tests(
            Arc::clone(&repository),
        ));
    let admin_state = AdminAppState::new(&state);

    assert!(
        aether_admin_auth::compensate_standalone_api_key_creation(&admin_state, api_key_id)
            .await
            .is_err()
    );
    assert!(state
        .find_wallet(WalletLookupKey::ApiKeyId(api_key_id))
        .await
        .expect("wallet lookup should succeed")
        .is_some());
    assert!(repository
        .find_export_standalone_api_key_by_id(api_key_id)
        .await
        .expect("key lookup should succeed")
        .is_some());
}
