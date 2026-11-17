//! Pool-score rebuild: walk the provider catalog, score each key, upsert the rows.
//!
//! It needs two handles from the process it runs in — the data layer and the
//! runtime KV store its cursors live in — and nothing else. Those two live behind
//! [`MaintenanceHost`].

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aether_data_contracts::repository::pool_scores::GetPoolMemberScoresByIdsQuery;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use tracing::debug;

use aether_ai_planner::pool_scores::build_provider_key_pool_score_upsert;
use aether_contracts::ContractError;
use aether_provider_pool::config::admin_provider_pool_config;
use aether_provider_pool::config::AdminProviderPoolConfig;

use crate::env::{env_u64, env_usize};
use crate::host::MaintenanceHost;

const POOL_SCORE_REBUILD_PROVIDER_CURSOR_KEY: &str = "ap:pool_score_rebuild:provider_cursor";
const POOL_SCORE_REBUILD_PROVIDER_OFFSET_PREFIX: &str = "ap:pool_score_rebuild:provider_offset";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolScoreRebuildRunSummary {
    pub providers_checked: usize,
    pub providers_scored: usize,
    pub keys_seen: usize,
    pub scores_upserted: usize,
}

impl PoolScoreRebuildRunSummary {
    const fn empty() -> Self {
        Self {
            providers_checked: 0,
            providers_scored: 0,
            keys_seen: 0,
            scores_upserted: 0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PoolScoreRebuildWorkerConfig {
    pub interval: Duration,
    pub max_upserts_per_tick: usize,
}

const DEFAULT_INTERVAL_SECONDS: u64 = 300;
const MIN_INTERVAL_SECONDS: u64 = 30;
const DEFAULT_MAX_UPSERTS_PER_TICK: usize = 20_000;

impl PoolScoreRebuildWorkerConfig {
    /// Read the knobs from the environment, clamping them the way the worker
    /// assumes: a zero interval would spin and a zero batch would never make
    /// progress.
    pub fn from_env() -> Self {
        let interval_seconds = env_u64(
            "POOL_SCORE_REBUILD_INTERVAL_SECONDS",
            DEFAULT_INTERVAL_SECONDS,
        )
        .max(MIN_INTERVAL_SECONDS);
        let max_upserts_per_tick = env_usize(
            "POOL_SCORE_REBUILD_MAX_UPSERTS_PER_TICK",
            DEFAULT_MAX_UPSERTS_PER_TICK,
        )
        .max(1);
        Self {
            interval: Duration::from_secs(interval_seconds),
            max_upserts_per_tick,
        }
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

async fn load_runtime_usize<H: MaintenanceHost + ?Sized>(state: &H, key: &str) -> usize {
    state
        .runtime_state()
        .kv_get(key)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

async fn store_runtime_usize<H: MaintenanceHost + ?Sized>(state: &H, key: &str, value: usize) {
    if let Err(err) = state
        .runtime_state()
        .kv_set(key, value.to_string(), None)
        .await
    {
        debug!(
            key,
            error = ?err,
            "gateway pool score rebuild: failed to store cursor"
        );
    }
}

fn provider_offset_cursor_key(provider_id: &str) -> String {
    format!("{POOL_SCORE_REBUILD_PROVIDER_OFFSET_PREFIX}:{provider_id}")
}

pub async fn ensure_provider_key_pool_scores_for_keys<H: MaintenanceHost + ?Sized>(
    state: &H,
    provider: &StoredProviderCatalogProvider,
    pool_config: &AdminProviderPoolConfig,
    _endpoints: &[StoredProviderCatalogEndpoint],
    keys: &[StoredProviderCatalogKey],
    now_unix_secs: u64,
    max_upserts: usize,
) -> Result<usize, ContractError> {
    if max_upserts == 0
        || keys.is_empty()
        || !state.pool_scores_readable()
        || !state.pool_scores_writable()
    {
        return Ok(0);
    }

    let keys = keys
        .iter()
        .filter(|key| key.is_active && key.provider_id == provider.id)
        .collect::<Vec<_>>();
    if keys.is_empty() {
        return Ok(0);
    }

    let build_items = keys
        .into_iter()
        .take(max_upserts)
        .map(|key| {
            let draft = build_provider_key_pool_score_upsert(
                key,
                provider.provider_type.as_str(),
                None,
                now_unix_secs,
                pool_config.score_rules,
            );
            (key, draft.id)
        })
        .collect::<Vec<_>>();
    if build_items.is_empty() {
        return Ok(0);
    }

    let existing_score_ids = state
        .pool_member_scores(&GetPoolMemberScoresByIdsQuery {
            ids: build_items
                .iter()
                .map(|(_, score_id)| score_id.clone())
                .collect(),
        })
        .await
        .unwrap_or_else(|err| {
            debug!(
                provider_id = %provider.id,
                error = ?err,
                "gateway pool score ensure: failed to read existing scores by id"
            );
            Vec::new()
        })
        .into_iter()
        .map(|score| score.id)
        .collect::<std::collections::BTreeSet<_>>();

    let mut upserted = 0usize;
    for (key, score_id) in &build_items {
        if existing_score_ids.contains(score_id) {
            continue;
        }
        let upsert = build_provider_key_pool_score_upsert(
            key,
            provider.provider_type.as_str(),
            None,
            now_unix_secs,
            pool_config.score_rules,
        );
        if state
            .upsert_pool_member_score(upsert)
            .await
            .map_err(|err| ContractError::Internal(format!("{err:?}")))?
            .is_some()
        {
            upserted = upserted.saturating_add(1);
        }
    }

    Ok(upserted)
}

pub async fn perform_pool_score_rebuild_once_with_config<H: MaintenanceHost + ?Sized>(
    state: &H,
    config: PoolScoreRebuildWorkerConfig,
) -> Result<PoolScoreRebuildRunSummary, ContractError> {
    if !state.catalog_readable() || !state.pool_scores_readable() || !state.pool_scores_writable() {
        return Ok(PoolScoreRebuildRunSummary::empty());
    }

    let mut providers = state
        .catalog_providers(true)
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))?
        .into_iter()
        .filter_map(|provider| {
            admin_provider_pool_config(&provider).map(|config| (provider, config))
        })
        .collect::<Vec<_>>();
    providers.sort_by(|left, right| left.0.id.cmp(&right.0.id));
    if providers.is_empty() {
        return Ok(PoolScoreRebuildRunSummary::empty());
    }

    let provider_ids = providers
        .iter()
        .map(|(provider, _)| provider.id.clone())
        .collect::<Vec<_>>();
    let mut key_ids_by_provider = BTreeMap::new();
    for summary in state
        .catalog_key_summaries(&provider_ids)
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))?
    {
        if !summary.is_active {
            continue;
        }
        key_ids_by_provider
            .entry(summary.provider_id.clone())
            .or_insert_with(Vec::new)
            .push(summary.id);
    }
    for key_ids in key_ids_by_provider.values_mut() {
        key_ids.sort();
    }

    let now = now_unix_secs();
    let mut summary = PoolScoreRebuildRunSummary {
        providers_checked: providers.len(),
        ..PoolScoreRebuildRunSummary::empty()
    };

    let start_provider_index =
        load_runtime_usize(state, POOL_SCORE_REBUILD_PROVIDER_CURSOR_KEY).await % providers.len();
    let mut last_provider_index = None;
    for provider_index in
        (0..providers.len()).map(|offset| (start_provider_index + offset) % providers.len())
    {
        if summary.scores_upserted >= config.max_upserts_per_tick {
            break;
        }
        last_provider_index = Some(provider_index);
        let (provider, pool_config) = providers[provider_index].clone();
        let key_ids = key_ids_by_provider.remove(&provider.id).unwrap_or_default();
        if key_ids.is_empty() {
            continue;
        }
        let total_keys = key_ids.len();
        let provider_cursor_key = provider_offset_cursor_key(&provider.id);
        let provider_cursor = load_runtime_usize(state, &provider_cursor_key).await % total_keys;
        let remaining_budget = config
            .max_upserts_per_tick
            .saturating_sub(summary.scores_upserted);
        let provider_budget = remaining_budget.min(total_keys);
        let selected_ids = (0..provider_budget)
            .map(|offset| {
                let key_index = (provider_cursor + offset) % total_keys;
                key_ids[key_index].clone()
            })
            .collect::<Vec<_>>();
        let mut selected_keys_by_id = state
            .catalog_keys_by_ids(&selected_ids)
            .await
            .map_err(|err| ContractError::Internal(err.to_string()))?
            .into_iter()
            .filter(|key| key.is_active && key.provider_id == provider.id)
            .map(|key| (key.id.clone(), key))
            .collect::<BTreeMap<_, _>>();
        let selected_keys = selected_ids
            .iter()
            .filter_map(|key_id| selected_keys_by_id.remove(key_id))
            .collect::<Vec<_>>();
        let mut build_items = Vec::with_capacity(selected_keys.len());
        for offset in 0..provider_budget {
            let Some(key) = selected_keys.get(offset) else {
                break;
            };
            let draft = build_provider_key_pool_score_upsert(
                key,
                provider.provider_type.as_str(),
                None,
                now,
                pool_config.score_rules,
            );
            build_items.push((offset, draft.id));
        }
        if build_items.is_empty() {
            store_runtime_usize(
                state,
                &provider_cursor_key,
                (provider_cursor + provider_budget) % total_keys,
            )
            .await;
            continue;
        }
        let existing_scores = state
            .pool_member_scores(&GetPoolMemberScoresByIdsQuery {
                ids: build_items
                    .iter()
                    .map(|(_, score_id)| score_id.clone())
                    .collect(),
            })
            .await
            .unwrap_or_else(|err| {
                debug!(
                    provider_id = %provider.id,
                    error = ?err,
                    "gateway pool score rebuild: failed to read existing scores by id"
                );
                Vec::new()
            })
            .into_iter()
            .map(|score| (score.id.clone(), score))
            .collect::<BTreeMap<_, _>>();
        let mut provider_upserts = 0usize;
        summary.keys_seen = summary.keys_seen.saturating_add(total_keys);
        for (key_index, score_id) in &build_items {
            if summary.scores_upserted >= config.max_upserts_per_tick {
                break;
            }
            let key = &selected_keys[*key_index];
            let existing = existing_scores.get(score_id);
            let upsert = build_provider_key_pool_score_upsert(
                key,
                provider.provider_type.as_str(),
                existing,
                now,
                pool_config.score_rules,
            );
            if state
                .upsert_pool_member_score(upsert)
                .await
                .map_err(|err| ContractError::Internal(format!("{err:?}")))?
                .is_some()
            {
                summary.scores_upserted = summary.scores_upserted.saturating_add(1);
                provider_upserts = provider_upserts.saturating_add(1);
            }
        }
        store_runtime_usize(
            state,
            &provider_cursor_key,
            (provider_cursor + provider_budget) % total_keys,
        )
        .await;
        if provider_upserts > 0 {
            summary.providers_scored = summary.providers_scored.saturating_add(1);
        }
    }
    if let Some(last_provider_index) = last_provider_index {
        store_runtime_usize(
            state,
            POOL_SCORE_REBUILD_PROVIDER_CURSOR_KEY,
            (last_provider_index + 1) % providers.len(),
        )
        .await;
    }

    Ok(summary)
}
