//! Public-support fixtures specific to the CRUD/read-only front-door batch.
//!
//! Generic helpers (`start_auth_gateway_with_*`, `spawn_gateway`, usage/audit
//! samples, the local-404 assertion) live in `public_support_support/mod.rs` so
//! the auth/misc batch and this one share one copy. Only the fixtures and the
//! two scenario-shaped starters that are unique to this batch live here.

#![allow(dead_code)] // every integration target links only part of this module

use std::sync::Arc;

use aether_data_contracts::repository::announcements::{
    AnnouncementReadRepository, AnnouncementWriteRepository,
};
use aether_data_contracts::repository::global_models::{
    StoredPublicCatalogModel, StoredPublicGlobalModel,
};
use aether_data_contracts::repository::management_tokens::{
    StoredManagementToken, StoredManagementTokenUserSummary, StoredManagementTokenWithUser,
};
use aether_data_contracts::repository::usage::UsageRepository;
use aether_data_contracts::repository::users::{
    StoredUserAuthRecord, StoredUserSessionRecord, UserReadRepository,
};
use aether_data_contracts::repository::wallet::StoredWalletSnapshot;
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_data_memory::wallet::InMemoryWalletRepository;
use aether_gateway::AppState;
use aether_gateway_data::GatewayDataState;
use aether_gateway_fixtures::ts;
use aether_testkit::SpawnedServer;
use serde_json::json;

/// Account sessions are seeded through the data-layer user reader: the
/// integration build has no `AppState::auth_session_store` fallback.
pub fn user_repository_with_sessions(
    user: StoredUserAuthRecord,
    sessions: impl IntoIterator<Item = StoredUserSessionRecord>,
) -> Arc<dyn UserReadRepository> {
    Arc::new(InMemoryUserReadRepository::seed_auth_users([user]).with_user_sessions(sessions))
}

/// Authenticated local user with announcement read/write data.
#[allow(clippy::type_complexity)]
pub async fn start_auth_announcement_gateway_with_state<T>(
    user: StoredUserAuthRecord,
    wallet: StoredWalletSnapshot,
    sessions: impl IntoIterator<Item = StoredUserSessionRecord>,
    announcement_repository: Arc<T>,
) -> (
    String,
    Arc<std::sync::Mutex<usize>>,
    SpawnedServer,
    SpawnedServer,
)
where
    T: AnnouncementReadRepository + AnnouncementWriteRepository + 'static,
{
    let user_repository = user_repository_with_sessions(user, sessions);
    let wallet_repository = Arc::new(InMemoryWalletRepository::seed([wallet]));
    let data = GatewayDataState::with_announcement_user_and_wallet_for_tests(
        announcement_repository,
        user_repository,
        wallet_repository,
    );
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(data);
    crate::public_support_support::start_auth_gateway_with_builder(|| state).await
}

/// Authenticated local user with wallet, usage and provider-catalog data.
#[allow(clippy::type_complexity)]
pub async fn start_auth_dashboard_gateway_with_state<TUsage, TCatalog>(
    user: StoredUserAuthRecord,
    wallet: StoredWalletSnapshot,
    sessions: impl IntoIterator<Item = StoredUserSessionRecord>,
    usage_repository: Arc<TUsage>,
    provider_catalog_repository: Arc<TCatalog>,
) -> (
    String,
    Arc<std::sync::Mutex<usize>>,
    SpawnedServer,
    SpawnedServer,
)
where
    TUsage: UsageRepository + 'static,
    TCatalog: aether_data_contracts::repository::provider_catalog::ProviderCatalogReadRepository
        + 'static,
{
    let user_repository = user_repository_with_sessions(user, sessions);
    let wallet_repository = Arc::new(InMemoryWalletRepository::seed([wallet]));
    let data = GatewayDataState::with_user_wallet_and_usage_for_tests(
        user_repository,
        wallet_repository,
        usage_repository,
    )
    .with_provider_catalog_reader(provider_catalog_repository);
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(data);
    crate::public_support_support::start_auth_gateway_with_builder(|| state).await
}

/// User repository that also carries the fixed administrator user/session the
/// admin front-door routes authenticate against.
pub fn test_admin_user_repository() -> Arc<InMemoryUserReadRepository> {
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users([
            aether_gateway_fixtures::test_admin_user_record(),
        ])
        .with_user_sessions([aether_gateway_fixtures::test_admin_session_record(
            aether_gateway_fixtures::TEST_ADMIN_SESSION_ID,
            aether_gateway_fixtures::TEST_ADMIN_DEVICE_ID,
        )]),
    )
}

/// User repository for an authenticated local user without a wallet.
pub fn seeded_user_repository(
    user: StoredUserAuthRecord,
    session: StoredUserSessionRecord,
) -> Arc<InMemoryUserReadRepository> {
    Arc::new(InMemoryUserReadRepository::seed_auth_users([user]).with_user_sessions([session]))
}

pub fn sample_users_me_management_token(
    token_id: &str,
    user_id: &str,
    username: &str,
    is_active: bool,
) -> StoredManagementTokenWithUser {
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
        "user".to_string(),
    )
    .expect("management token user should build");
    StoredManagementTokenWithUser::new(token, user)
}

pub fn sample_public_global_model(
    id: &str,
    name: &str,
    display_name: &str,
    is_active: bool,
) -> StoredPublicGlobalModel {
    StoredPublicGlobalModel::new(
        id.to_string(),
        name.to_string(),
        Some(display_name.to_string()),
        is_active,
        Some(0.02),
        Some(json!({"tiers":[{"up_to": null, "input_price_per_1m": 3.0, "output_price_per_1m": 15.0}]})),
        Some(json!(["vision"])),
        Some(json!({"family": "test"})),
        0,
    )
    .expect("global model should build")
}

pub fn sample_public_catalog_model(
    id: &str,
    provider_id: &str,
    provider_name: &str,
    provider_model_name: &str,
    name: &str,
    display_name: &str,
) -> StoredPublicCatalogModel {
    StoredPublicCatalogModel::new(
        id.to_string(),
        provider_id.to_string(),
        provider_name.to_string(),
        provider_model_name.to_string(),
        name.to_string(),
        display_name.to_string(),
        Some(format!("{display_name} description")),
        Some(format!("https://cdn.example/{name}.png")),
        Some(3.0),
        Some(15.0),
        Some(1.5),
        Some(0.3),
        Some(true),
        Some(true),
        Some(true),
        Some(false),
        true,
    )
    .expect("public catalog model should build")
}

pub const TEST_PAYMENT_CALLBACK_SECRET: &str = "test-callback-secret-0123456789abcdef";

fn canonicalize_test_json(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut entries = map.iter().collect::<Vec<_>>();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            let mut object = serde_json::Map::new();
            for (key, value) in entries {
                object.insert(key.clone(), canonicalize_test_json(value));
            }
            serde_json::Value::Object(object)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(canonicalize_test_json).collect())
        }
        _ => value.clone(),
    }
}

pub fn build_test_payment_callback_signature(payload: &serde_json::Value, secret: &str) -> String {
    use hmac::{KeyInit, Mac};

    let canonical = serde_json::to_string(&canonicalize_test_json(payload))
        .expect("payment callback payload should serialize");
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes())
        .expect("payment callback secret should build");
    mac.update(canonical.as_bytes());
    let signature = mac.finalize().into_bytes();
    signature.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Serializes the payment-callback scenarios that mutate the callback secret.
pub fn payment_callback_env_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    &LOCK
}
