use std::time::Duration;

use tracing::{debug, info, warn};

use aether_gateway_maintenance_core::host::MaintenanceHost;
pub(crate) use aether_gateway_maintenance_core::pool_score_rebuild::{
    ensure_provider_key_pool_scores_for_keys, perform_pool_score_rebuild_once_with_config,
    PoolScoreRebuildWorkerConfig,
};

use crate::AppState;

const POOL_SCORE_REBUILD_DEFAULT_INTERVAL_SECONDS: u64 = 300;
const POOL_SCORE_REBUILD_MIN_INTERVAL_SECONDS: u64 = 30;
const POOL_SCORE_REBUILD_DEFAULT_MAX_UPSERTS_PER_TICK: usize = 20_000;

fn env_u64(name: &str, default_value: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(default_value)
}

fn env_usize(name: &str, default_value: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(default_value)
}

fn config_from_env() -> PoolScoreRebuildWorkerConfig {
    let interval_seconds = env_u64(
        "POOL_SCORE_REBUILD_INTERVAL_SECONDS",
        POOL_SCORE_REBUILD_DEFAULT_INTERVAL_SECONDS,
    )
    .max(POOL_SCORE_REBUILD_MIN_INTERVAL_SECONDS);
    let max_upserts_per_tick = env_usize(
        "POOL_SCORE_REBUILD_MAX_UPSERTS_PER_TICK",
        POOL_SCORE_REBUILD_DEFAULT_MAX_UPSERTS_PER_TICK,
    )
    .max(1);
    PoolScoreRebuildWorkerConfig {
        interval: Duration::from_secs(interval_seconds),
        max_upserts_per_tick,
    }
}

/// The spawn wrapper: it is the only part that needs the whole `AppState`, because
/// the task it spawns outlives the request and holds one.
pub(crate) fn spawn_pool_score_rebuild_worker(
    state: AppState,
) -> Option<tokio::task::JoinHandle<()>> {
    if !state.data().has_provider_catalog_reader()
        || !state.data().has_pool_score_reader()
        || !state.data().has_pool_score_writer()
    {
        return None;
    }

    let config = config_from_env();
    Some(crate::task_runtime::spawn_singleton_worker(
        state,
        crate::task_runtime::TASK_KEY_POOL_SCORE_REBUILD,
        move |state| async move {
            if let Err(err) = perform_pool_score_rebuild_once_with_config(&state, config).await {
                warn!(
                    error = ?err,
                    "gateway pool score rebuild initial tick failed"
                );
            }
            let mut interval = tokio::time::interval(config.interval);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut deferred_since = None;
            loop {
                interval.tick().await;
                if state
                    .data()
                    .should_defer_maintenance_for_database_pool_pressure(&mut deferred_since)
                {
                    debug!(
                        event_name = "maintenance_worker_deferred",
                        log_type = "ops",
                        worker = "pool_score_rebuild",
                        "gateway pool score rebuild deferred because database pool has no idle reserve"
                    );
                    continue;
                }
                match perform_pool_score_rebuild_once_with_config(&state, config).await {
                    Ok(summary) if summary.scores_upserted > 0 => {
                        info!(
                            providers_checked = summary.providers_checked,
                            providers_scored = summary.providers_scored,
                            keys_seen = summary.keys_seen,
                            scores_upserted = summary.scores_upserted,
                            "gateway pool score rebuild completed"
                        );
                    }
                    Ok(_) => {}
                    Err(err) => {
                        warn!(
                            error = ?err,
                            "gateway pool score rebuild worker tick failed"
                        );
                    }
                }
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;

    use aether_data_contracts::repository::pool_scores::{
        GetPoolMemberScoresByIdsQuery, PoolMemberIdentity,
    };
    use aether_data_contracts::repository::provider_catalog::{
        ProviderCatalogKeyListQuery, ProviderCatalogReadRepository, StoredProviderCatalogEndpoint,
        StoredProviderCatalogKey, StoredProviderCatalogKeyMaintenanceSummary,
        StoredProviderCatalogKeyPage, StoredProviderCatalogKeyStats, StoredProviderCatalogProvider,
    };
    use aether_data_contracts::DataLayerError;
    use aether_data_memory::pool_scores::InMemoryPoolMemberScoreRepository;
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use aether_gateway_maintenance_core::pool_score_rebuild::PoolScoreRebuildRunSummary;
    use serde_json::json;

    use crate::data::GatewayDataState;

    struct NoWideKeyProviderCatalogReadRepository {
        inner: InMemoryProviderCatalogReadRepository,
    }

    impl NoWideKeyProviderCatalogReadRepository {
        fn seed(
            providers: Vec<StoredProviderCatalogProvider>,
            endpoints: Vec<StoredProviderCatalogEndpoint>,
            keys: Vec<StoredProviderCatalogKey>,
        ) -> Self {
            Self {
                inner: InMemoryProviderCatalogReadRepository::seed(providers, endpoints, keys),
            }
        }
    }

    #[async_trait::async_trait]
    impl ProviderCatalogReadRepository for NoWideKeyProviderCatalogReadRepository {
        async fn list_providers(
            &self,
            active_only: bool,
        ) -> Result<Vec<StoredProviderCatalogProvider>, DataLayerError> {
            self.inner.list_providers(active_only).await
        }

        async fn list_providers_by_ids(
            &self,
            provider_ids: &[String],
        ) -> Result<Vec<StoredProviderCatalogProvider>, DataLayerError> {
            self.inner.list_providers_by_ids(provider_ids).await
        }

        async fn list_endpoints_by_ids(
            &self,
            endpoint_ids: &[String],
        ) -> Result<Vec<StoredProviderCatalogEndpoint>, DataLayerError> {
            self.inner.list_endpoints_by_ids(endpoint_ids).await
        }

        async fn list_endpoints_by_provider_ids(
            &self,
            provider_ids: &[String],
        ) -> Result<Vec<StoredProviderCatalogEndpoint>, DataLayerError> {
            self.inner
                .list_endpoints_by_provider_ids(provider_ids)
                .await
        }

        async fn list_keys_by_ids(
            &self,
            key_ids: &[String],
        ) -> Result<Vec<StoredProviderCatalogKey>, DataLayerError> {
            self.inner.list_keys_by_ids(key_ids).await
        }

        async fn list_keys_by_provider_ids(
            &self,
            _provider_ids: &[String],
        ) -> Result<Vec<StoredProviderCatalogKey>, DataLayerError> {
            panic!("pool score rebuild should not read full provider key lists");
        }

        async fn list_key_summaries_by_provider_ids(
            &self,
            provider_ids: &[String],
        ) -> Result<Vec<StoredProviderCatalogKey>, DataLayerError> {
            self.inner
                .list_key_summaries_by_provider_ids(provider_ids)
                .await
        }

        async fn list_key_maintenance_summaries_by_provider_ids(
            &self,
            provider_ids: &[String],
        ) -> Result<Vec<StoredProviderCatalogKeyMaintenanceSummary>, DataLayerError> {
            self.inner
                .list_key_maintenance_summaries_by_provider_ids(provider_ids)
                .await
        }

        async fn list_keys_page(
            &self,
            query: &ProviderCatalogKeyListQuery,
        ) -> Result<StoredProviderCatalogKeyPage, DataLayerError> {
            self.inner.list_keys_page(query).await
        }

        async fn list_key_stats_by_provider_ids(
            &self,
            provider_ids: &[String],
        ) -> Result<Vec<StoredProviderCatalogKeyStats>, DataLayerError> {
            self.inner
                .list_key_stats_by_provider_ids(provider_ids)
                .await
        }
    }

    fn provider(id: &str) -> StoredProviderCatalogProvider {
        let mut provider = StoredProviderCatalogProvider::new(
            id.to_string(),
            id.to_string(),
            None,
            "openai".to_string(),
        )
        .expect("provider should build");
        provider.config = Some(json!({ "pool_advanced": {} }));
        provider
    }

    fn key(id: &str, active: bool) -> StoredProviderCatalogKey {
        StoredProviderCatalogKey::new(
            id.to_string(),
            "provider-1".to_string(),
            id.to_string(),
            "oauth".to_string(),
            None,
            active,
        )
        .expect("key should build")
    }

    fn score_id(provider_id: &str, key_id: &str) -> String {
        let identity =
            PoolMemberIdentity::provider_api_key(provider_id.to_string(), key_id.to_string());
        crate::ai_serving::provider_key_pool_score_id(
            &identity,
            &crate::ai_serving::provider_key_pool_score_scope(),
        )
    }

    #[tokio::test]
    async fn pool_score_rebuild_uses_maintenance_summaries_before_full_key_load() {
        let provider = provider("provider-1");
        let provider_catalog_repository = Arc::new(NoWideKeyProviderCatalogReadRepository::seed(
            vec![provider],
            Vec::new(),
            vec![
                key("key-a", true),
                key("key-b", true),
                key("key-disabled", false),
            ],
        ));
        let pool_score_repository = Arc::new(InMemoryPoolMemberScoreRepository::default());
        let data =
            GatewayDataState::with_provider_catalog_reader_for_tests(provider_catalog_repository)
                .with_pool_score_repository_for_tests(Arc::clone(&pool_score_repository));
        let state = AppState::new()
            .expect("gateway should build")
            .with_data_state_for_tests(data);

        let summary = perform_pool_score_rebuild_once_with_config(
            &state,
            PoolScoreRebuildWorkerConfig {
                interval: Duration::from_secs(60),
                max_upserts_per_tick: 1,
            },
        )
        .await
        .expect("rebuild should succeed");

        assert_eq!(
            summary,
            PoolScoreRebuildRunSummary {
                providers_checked: 1,
                providers_scored: 1,
                keys_seen: 2,
                scores_upserted: 1,
            }
        );

        let scores = state
            .data
            .get_pool_member_scores_by_ids(&GetPoolMemberScoresByIdsQuery {
                ids: vec![
                    score_id("provider-1", "key-a"),
                    score_id("provider-1", "key-b"),
                ],
            })
            .await
            .expect("scores should load");
        assert_eq!(scores.len(), 1);
        assert_eq!(scores[0].member_id, "key-a");
    }
}
