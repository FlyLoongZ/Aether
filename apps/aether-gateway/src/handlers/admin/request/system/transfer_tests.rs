//! The two system-transfer tests that need a real `AppState`.
//!
//! Everything else moved with the code to `aether-admin-system-transfer`. These two
//! cannot: one seeds an in-memory global-model repository through
//! `with_data_state_for_tests` and asserts on a paged catalogue, the other wires a
//! closed Postgres pool to prove a failed OAuth pool-score seed aborts the import. A
//! crate-side host would have to reimplement both, and would then be asserting about
//! its own reimplementation.

use std::sync::Arc;

use aether_data_contracts::repository::global_models::{
    StoredAdminGlobalModel, StoredAdminProviderModel,
};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_memory::global_models::InMemoryGlobalModelReadRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_data_postgres::PostgresPoolMemberScoreRepository;
use serde_json::json;

use crate::AppState;
use aether_contracts::ContractError;
use aether_gateway_data::GatewayDataState;

fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
        .expect("test timestamp should be in range")
}

#[tokio::test]
async fn system_transfer_model_queries_read_every_page() {
    let global_models = (0..3)
        .map(|index| {
            StoredAdminGlobalModel::new(
                format!("global-{index}"),
                format!("model-{index}"),
                format!("Model {index}"),
                true,
                None,
                None,
                None,
                None,
                0,
                0,
                0,
                Some(ts(index)),
                None,
            )
            .expect("test global model should be valid")
        })
        .collect::<Vec<_>>();
    let provider_models = (0..3)
        .map(|index| StoredAdminProviderModel {
            id: format!("provider-model-{index}"),
            provider_id: "provider-1".to_string(),
            global_model_id: format!("global-{index}"),
            provider_model_name: format!("upstream-model-{index}"),
            provider_model_mappings: None,
            price_per_request: None,
            tiered_pricing: None,
            supports_vision: None,
            supports_function_calling: None,
            supports_streaming: None,
            supports_extended_thinking: None,
            supports_image_generation: None,
            is_active: true,
            is_available: true,
            config: None,
            created_at: Some(ts(index)),
            updated_at: None,
            global_model_name: Some(format!("model-{index}")),
            global_model_display_name: Some(format!("Model {index}")),
            global_model_default_price_per_request: None,
            global_model_default_tiered_pricing: None,
            global_model_supported_capabilities: None,
            global_model_config: None,
        })
        .collect::<Vec<_>>();
    let repository = Arc::new(
        InMemoryGlobalModelReadRepository::seed(Vec::new())
            .with_admin_global_models(global_models)
            .with_admin_provider_models(provider_models),
    );
    let app = AppState::new()
        .expect("test app state should build")
        .with_data_state_for_tests(
            GatewayDataState::disabled().with_global_model_repository_for_tests(repository),
        );
    let state = &app;

    let global_models = aether_admin_system_transfer::export::
        list_all_admin_global_models_for_system_transfer_with_page_limit(state, 2)
            .await
            .expect("all global-model pages should load");
    let provider_models = aether_admin_system_transfer::export::
        list_all_admin_provider_models_for_system_transfer_with_page_limit(state, "provider-1", 2)
            .await
            .expect("all provider-model pages should load");

    assert_eq!(global_models.len(), 3);
    assert_eq!(provider_models.len(), 3);
    assert_eq!(
        global_models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        vec!["global-0", "global-1", "global-2"]
    );
    assert_eq!(
        provider_models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        vec!["provider-model-2", "provider-model-1", "provider-model-0"]
    );
}

#[tokio::test]
async fn oauth_pool_score_persistence_failure_is_propagated() {
    let mut provider = StoredProviderCatalogProvider::new(
        "provider-1".to_string(),
        "Provider One".to_string(),
        None,
        "codex".to_string(),
    )
    .expect("provider should build");
    provider.config = Some(json!({"pool_advanced": {}}));
    let key = StoredProviderCatalogKey::new(
        "key-1".to_string(),
        provider.id.clone(),
        "OAuth Key".to_string(),
        "oauth".to_string(),
        None,
        true,
    )
    .expect("key should build");
    let provider_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        Vec::new(),
        vec![key.clone()],
    ));
    let no_writer_app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(Arc::clone(
                &provider_repository,
            )),
        );
    aether_admin_system_transfer::seed_imported_oauth_pool_score(
        &no_writer_app,
        "provider-1",
        &key,
        99,
    )
    .await
    .expect("a disabled score writer remains an allowed no-op");

    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy("postgres://localhost/aether")
        .expect("postgres pool should build");
    let score_repository = Arc::new(PostgresPoolMemberScoreRepository::new(pool.clone()));
    pool.close().await;
    let app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(provider_repository)
                .with_pool_score_repository_for_tests(score_repository),
        );

    let error =
        aether_admin_system_transfer::seed_imported_oauth_pool_score(&app, "provider-1", &key, 100)
            .await
            .expect_err("closed pool must fail OAuth score recovery");
    let ContractError::Internal(message) = error else {
        panic!("a closed pool is an internal failure");
    };
    assert!(message.contains("failed to recover OAuth pool score for key 'key-1'"));
}
