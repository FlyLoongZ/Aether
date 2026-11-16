use super::cache_affinity::{
    admin_monitoring_cache_affinity_record, admin_monitoring_cache_affinity_record_identity,
    admin_monitoring_scheduler_affinity_record,
    admin_monitoring_scheduler_affinity_record_from_raw,
};
use super::cache_types::{AdminMonitoringCacheAffinityRecord, AdminMonitoringCacheSnapshot};
use crate::stats::round_to;
use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;
use aether_data_contracts::repository::usage::UsageCacheHitSummaryQuery;
use aether_scheduler_core::SCHEDULER_AFFINITY_TTL;

async fn count_admin_monitoring_cache_affinity_entries<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> usize {
    list_admin_monitoring_cache_affinity_records(state)
        .await
        .map(|items| items.len())
        .unwrap_or_else(|_| {
            state
                .list_scheduler_affinity_entries(SCHEDULER_AFFINITY_TTL)
                .len()
        })
}

use crate::host::ObservabilityHost;
#[cfg(any(test, feature = "testkit"))]
pub(super) fn load_admin_monitoring_cache_affinity_entries_for_tests<
    H: ObservabilityHost + ?Sized,
>(
    state: &AdminAppState<'_, H>,
) -> Vec<(String, String)> {
    state.list_admin_monitoring_cache_affinity_entries_for_tests()
}

#[cfg(not(any(test, feature = "testkit")))]
pub(super) fn load_admin_monitoring_cache_affinity_entries_for_tests<
    H: ObservabilityHost + ?Sized,
>(
    _state: &AdminAppState<'_, H>,
) -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(any(test, feature = "testkit"))]
fn load_admin_monitoring_redis_keys_for_tests<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Vec<String> {
    state.list_admin_monitoring_redis_keys_for_tests()
}

#[cfg(not(any(test, feature = "testkit")))]
fn load_admin_monitoring_redis_keys_for_tests<H: ObservabilityHost + ?Sized>(
    _state: &AdminAppState<'_, H>,
) -> Vec<String> {
    Vec::new()
}

#[cfg(any(test, feature = "testkit"))]
fn delete_admin_monitoring_redis_keys_for_tests<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    raw_keys: &[String],
) -> usize {
    state.remove_admin_monitoring_redis_keys_for_tests(raw_keys)
}

#[cfg(not(any(test, feature = "testkit")))]
fn delete_admin_monitoring_redis_keys_for_tests<H: ObservabilityHost + ?Sized>(
    _state: &AdminAppState<'_, H>,
    _raw_keys: &[String],
) -> usize {
    0
}

fn admin_monitoring_test_key_matches_pattern(key: &str, pattern: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => key.starts_with(prefix),
        None => key == pattern,
    }
}

pub async fn list_admin_monitoring_namespaced_keys<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    pattern: &str,
) -> Result<Vec<String>, ContractError> {
    let keys = state
        .runtime()
        .scan_keys(pattern, 200)
        .await
        .map_err(|err| ContractError::Internal(format!("runtime cache scan failed: {err}")))?;
    if !keys.is_empty() {
        return Ok(keys);
    }

    let mut keys = load_admin_monitoring_redis_keys_for_tests(state)
        .into_iter()
        .filter(|key| admin_monitoring_test_key_matches_pattern(key, pattern))
        .collect::<Vec<_>>();
    keys.sort();
    Ok(keys)
}

pub async fn delete_admin_monitoring_namespaced_keys<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    raw_keys: &[String],
) -> Result<usize, ContractError> {
    if raw_keys.is_empty() {
        return Ok(0);
    }

    let deleted = state
        .runtime()
        .kv_delete_many(raw_keys)
        .await
        .map_err(|err| ContractError::Internal(format!("runtime cache delete failed: {err}")))?;
    if deleted > 0 {
        return Ok(deleted);
    }

    Ok(delete_admin_monitoring_redis_keys_for_tests(
        state, raw_keys,
    ))
}

pub async fn list_admin_monitoring_cache_affinity_records<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<Vec<AdminMonitoringCacheAffinityRecord>, ContractError> {
    list_admin_monitoring_cache_affinity_records_matching(state, None).await
}

pub async fn list_admin_monitoring_cache_affinity_records_by_affinity_keys<
    H: ObservabilityHost + ?Sized,
>(
    state: &AdminAppState<'_, H>,
    affinity_keys: &std::collections::BTreeSet<String>,
) -> Result<Vec<AdminMonitoringCacheAffinityRecord>, ContractError> {
    if affinity_keys.is_empty() {
        return Ok(Vec::new());
    }
    list_admin_monitoring_cache_affinity_records_matching(state, Some(affinity_keys)).await
}

async fn list_admin_monitoring_cache_affinity_records_matching<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    affinity_keys: Option<&std::collections::BTreeSet<String>>,
) -> Result<Vec<AdminMonitoringCacheAffinityRecord>, ContractError> {
    let mut records = Vec::new();
    let mut seen_record_ids = std::collections::BTreeSet::new();

    let mut push_record = |record: AdminMonitoringCacheAffinityRecord| {
        if seen_record_ids.insert(admin_monitoring_cache_affinity_record_identity(&record)) {
            records.push(record);
        }
    };
    let current_scheduler_affinity_epoch = state.scheduler_affinity_epoch();

    {
        let patterns = affinity_keys
            .map(|keys| {
                keys.iter()
                    .flat_map(|affinity_key| {
                        [
                            format!("cache_affinity:{affinity_key}:*"),
                            format!("scheduler_affinity:{affinity_key}:*"),
                            format!("scheduler_affinity:v2:{affinity_key}:*"),
                        ]
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| {
                vec![
                    "cache_affinity:*".to_string(),
                    "scheduler_affinity:*".to_string(),
                ]
            });

        for pattern in patterns {
            let keys = state
                .runtime()
                .scan_keys(&pattern, 200)
                .await
                .map_err(|err| {
                    ContractError::Internal(format!("runtime cache scan failed: {err}"))
                })?;
            if !keys.is_empty() {
                let raw_keys = keys
                    .iter()
                    .map(|key| state.runtime().strip_namespace(key).to_string())
                    .collect::<Vec<_>>();
                let values = state
                    .runtime()
                    .kv_get_many(&raw_keys)
                    .await
                    .map_err(|err| {
                        ContractError::Internal(format!("runtime cache mget failed: {err}"))
                    })?;
                for (key, raw_value) in keys.into_iter().zip(values) {
                    let Some(raw_value) = raw_value else {
                        continue;
                    };
                    let record = if key.contains("scheduler_affinity:") {
                        admin_monitoring_scheduler_affinity_record_from_raw(&key, &raw_value)
                    } else {
                        admin_monitoring_cache_affinity_record(&key, &raw_value)
                    };
                    let Some(record) = record else {
                        continue;
                    };
                    if key.contains("scheduler_affinity:")
                        && record
                            .scheduler_affinity_epoch
                            .is_some_and(|epoch| epoch != current_scheduler_affinity_epoch)
                    {
                        continue;
                    }
                    if affinity_keys.is_some_and(|keys| !keys.contains(&record.affinity_key)) {
                        continue;
                    }
                    push_record(record);
                }
            }
        }
    }

    for (key, raw_value) in load_admin_monitoring_cache_affinity_entries_for_tests(state) {
        let Some(record) = admin_monitoring_cache_affinity_record(&key, &raw_value) else {
            continue;
        };
        if affinity_keys.is_some_and(|keys| !keys.contains(&record.affinity_key)) {
            continue;
        }
        push_record(record);
    }

    let now_unix_secs = chrono::Utc::now().timestamp().max(0) as u64;
    for entry in state.list_scheduler_affinity_entries(SCHEDULER_AFFINITY_TTL) {
        let Some(record) = admin_monitoring_scheduler_affinity_record(
            &entry.cache_key,
            &entry.target,
            entry.epoch,
            entry.age,
            SCHEDULER_AFFINITY_TTL,
            now_unix_secs,
        ) else {
            continue;
        };
        if affinity_keys.is_some_and(|keys| !keys.contains(&record.affinity_key)) {
            continue;
        }
        push_record(record);
    }

    Ok(records)
}

pub async fn build_admin_monitoring_cache_snapshot<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<AdminMonitoringCacheSnapshot, ContractError> {
    let ordering_config = state
        .system_default_routing_ordering_config()
        .await?
        .unwrap_or_default();
    let scheduling_mode = ordering_config.scheduling_mode_str().to_string();
    let provider_priority_mode = ordering_config.priority_mode_str().to_string();

    let now = chrono::Utc::now();
    let usage_summary = if state.data().has_usage_reader() {
        state
            .data()
            .summarize_usage_cache_hit_summary(&UsageCacheHitSummaryQuery {
                created_from_unix_secs: (now - chrono::Duration::hours(24)).timestamp().max(0)
                    as u64,
                created_until_unix_secs: now.timestamp().max(0) as u64,
                user_id: None,
            })
            .await
            .map_err(crate::data_layer_error)?
    } else {
        Default::default()
    };
    let cache_hits = usage_summary.cache_hit_requests as usize;
    let cache_misses = usage_summary
        .total_requests
        .saturating_sub(usage_summary.cache_hit_requests) as usize;
    let cache_hit_rate = if usage_summary.total_requests == 0 {
        0.0
    } else {
        round_to(cache_hits as f64 / usage_summary.total_requests as f64, 4)
    };
    let total_affinities = count_admin_monitoring_cache_affinity_entries(state).await;
    let storage_type = state.runtime().backend_kind().as_str();
    let scheduler_name = if scheduling_mode == "cache_affinity" {
        "cache_aware".to_string()
    } else {
        "random".to_string()
    };

    Ok(AdminMonitoringCacheSnapshot {
        scheduler_name,
        scheduling_mode,
        provider_priority_mode,
        storage_type,
        total_affinities,
        cache_hits,
        cache_misses,
        cache_hit_rate,
        provider_switches: 0,
        key_switches: 0,
        cache_invalidations: 0,
    })
}
