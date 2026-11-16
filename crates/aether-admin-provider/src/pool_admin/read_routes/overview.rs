//! `GET /api/admin/pool/overview` — one row per pool-enabled provider.
//!
//! Two row sets and three runtime readings per provider: the key stats come from
//! the data layer, the cooldown counts from the pool's runtime keys, and the
//! probe hot-set / demand / burst figures from the runtime the maintenance
//! worker keeps. The payload shape itself is
//! `aether_provider_pool::build_admin_pool_overview_payload`.

use std::collections::BTreeMap;

use aether_admin_api::AdminAppState;
use aether_admin_observability::host::data_layer_error;
use aether_admin_values::provider::pool as admin_provider_pool_pure;
use aether_contracts::ContractError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

use super::{
    admin_provider_pool_config, build_admin_pool_error_response,
    read_admin_provider_pool_cooldown_counts,
    ADMIN_POOL_PROVIDER_CATALOG_READER_UNAVAILABLE_DETAIL,
};
use crate::host::ProviderHost;
use crate::shared::support::admin_provider_pool_quota_probe_active_members_key;

/// The maintenance worker's per-provider probe cap.
///
/// `maintenance::PoolQuotaProbeWorkerConfig` owns this knob for the worker and
/// `pool::runtime::reads` reads the same variable while holding a bare
/// `RuntimeState`; this reader takes the one field rather than either
/// duplicating the whole config struct or threading a host through a reader that
/// has none. Same variable, same default, same `usize::MAX` for "no cap".
const POOL_QUOTA_PROBE_MAX_KEYS_PER_PROVIDER_ENV: &str = "POOL_QUOTA_PROBE_MAX_KEYS_PER_PROVIDER";

fn pool_quota_probe_max_keys_per_provider() -> usize {
    std::env::var(POOL_QUOTA_PROBE_MAX_KEYS_PER_PROVIDER_ENV)
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(usize::MAX)
}

pub(super) async fn build_admin_pool_overview_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<Response<Body>, ContractError> {
    if !state.data().has_provider_catalog_reader() {
        return Ok(build_admin_pool_error_response(
            http::StatusCode::SERVICE_UNAVAILABLE,
            ADMIN_POOL_PROVIDER_CATALOG_READER_UNAVAILABLE_DETAIL,
        ));
    }

    let providers = state.list_provider_catalog_providers(false).await?;
    let pool_enabled_providers = providers
        .into_iter()
        .filter_map(|provider| {
            admin_provider_pool_config(&provider).map(|config| (provider, config))
        })
        .collect::<Vec<_>>();
    let provider_ids = pool_enabled_providers
        .iter()
        .map(|(provider, _)| provider.id.clone())
        .collect::<Vec<_>>();
    let (key_stats_result, cooldown_counts_by_provider) = tokio::join!(
        async {
            if provider_ids.is_empty() {
                Ok(Vec::new())
            } else {
                state
                    .data()
                    .list_provider_catalog_key_stats_by_provider_ids(&provider_ids)
                    .await
                    .map_err(data_layer_error)
            }
        },
        async {
            if provider_ids.is_empty() {
                std::collections::BTreeMap::new()
            } else {
                read_admin_provider_pool_cooldown_counts(state.runtime(), &provider_ids).await
            }
        },
    );
    let key_stats = key_stats_result?;
    let key_stats_by_provider = key_stats
        .into_iter()
        .map(|item| (item.provider_id.clone(), item))
        .collect::<BTreeMap<_, _>>();

    let max_keys_per_provider = pool_quota_probe_max_keys_per_provider();
    let runtime_metrics_by_provider =
        futures_util::future::join_all(pool_enabled_providers.iter().map(
            |(provider, pool_config)| {
                let provider_id = provider.id.clone();
                let probing_enabled = pool_config.probing_enabled;
                let active_keys = key_stats_by_provider
                    .get(&provider.id)
                    .map(|item| item.active_keys as usize)
                    .unwrap_or(0);

                async move {
                    let hot_count_future = async {
                        if probing_enabled {
                            state
                                .runtime()
                                .set_len(&admin_provider_pool_quota_probe_active_members_key(
                                    &provider_id,
                                ))
                                .await
                                .unwrap_or(0)
                        } else {
                            0
                        }
                    };
                    let demand_snapshot_future =
                        aether_provider_pool::read_provider_pool_demand_snapshot(
                            state.runtime(),
                            &provider_id,
                            active_keys,
                            max_keys_per_provider,
                        );
                    let burst_pending_future = async {
                        probing_enabled
                            && aether_provider_pool::provider_pool_burst_pending(
                                state.runtime(),
                                &provider_id,
                            )
                            .await
                    };
                    let (hot_count, demand_snapshot, burst_pending) = tokio::join!(
                        hot_count_future,
                        demand_snapshot_future,
                        burst_pending_future
                    );

                    (
                        provider_id,
                        json!({
                            "provider_hot_count": hot_count,
                            "provider_desired_hot": if probing_enabled {
                                demand_snapshot.desired_hot
                            } else {
                                0
                            },
                            "provider_in_flight": demand_snapshot.in_flight,
                            "provider_ema_in_flight": demand_snapshot.ema_in_flight,
                            "provider_burst_pending": burst_pending,
                        }),
                    )
                }
            },
        ))
        .await
        .into_iter()
        .collect::<BTreeMap<_, _>>();

    let providers = pool_enabled_providers
        .into_iter()
        .map(|(provider, _)| provider)
        .collect::<Vec<_>>();

    let mut payload = admin_provider_pool_pure::build_admin_pool_overview_payload(
        &providers,
        &key_stats_by_provider,
        &cooldown_counts_by_provider,
    );
    if let Some(items) = payload.get_mut("items").and_then(Value::as_array_mut) {
        for item in items {
            let Some(provider_id) = item.get("provider_id").and_then(Value::as_str) else {
                continue;
            };
            let Some(metrics) = runtime_metrics_by_provider.get(provider_id) else {
                continue;
            };
            let Some(item_object) = item.as_object_mut() else {
                continue;
            };
            if let Some(metrics_object) = metrics.as_object() {
                for (key, value) in metrics_object {
                    item_object.insert(key.clone(), value.clone());
                }
            }
        }
    }

    Ok(Json(payload).into_response())
}
