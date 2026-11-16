//! The two catalogue-wide views: the api-format status list and the summary.
//!
//! | builder | reads | answer |
//! | --- | --- | --- |
//! | [`build_admin_endpoint_health_status_payload`] | providers (active), their endpoints, their key summaries, the candidate timeline | one entry per api format: 60-segment timeline, details, totals, provider count |
//! | [`build_admin_health_summary_payload`] | providers, their endpoints, their key summaries | four counters per entity kind |
//!
//! # One format, two ways to be unhealthy
//!
//! Every format ends up with a `health_score` in `0.0..=1.0`, but the number is
//! derived from whichever source the window actually has:
//!
//! 1. **The timeline**, when any segment has completions: `healthy` counts full,
//!    `warning` counts `0.8`, `unknown` counts nothing. This is what the operator
//!    sees in the bar chart, so the score agrees with the bar chart.
//! 2. **The keys' own health scores**, averaged, when the timeline is empty but
//!    the format has keys. A format whose requests all failed *before* the window
//!    still has keys with an opinion.
//! 3. **`0.1`** when there are keys but none of them healthy enough to score, and
//!    **`0.0`** when the format has no keys at all.
//!
//! That ladder is the app's, carried verbatim: the console colours rows by it and
//! re-deriving it would re-colour the console.
//!
//! # Why the timeline is keyed by api format
//!
//! The data layer aggregates by *endpoint id* — that is the column it can group
//! on — and the view is per *api format*. So the rows are folded back through
//! `endpoint_to_format` (built while walking the active endpoints) and summed per
//! `(format, segment)`. An endpoint that is not in that map has been deactivated
//! between the two reads and is dropped rather than attributed to nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use aether_admin_api::AdminAppState;
use aether_contracts::{rfc3339_utc, rfc3339_utc_opt, UnixSecs};
use aether_data_contracts::repository::candidates::PublicHealthTimelineBucket;
use aether_gateway_handler_support::provider_key_auth::provider_key_effective_api_formats;
use aether_scheduler_core::{
    any_provider_key_circuit_open_at, is_provider_key_circuit_open_at, provider_key_health_score,
};
use serde_json::json;

use crate::{host::EndpointHost, public_views};

/// The console's bar chart is always 60 segments wide, regardless of lookback.
const ENDPOINT_HEALTH_TIMELINE_SEGMENTS: u32 = 60;

/// One entry per api format, sorted by health score descending.
///
/// `None` means a layer this view needs is not configured (the catalogue reader
/// or the candidate reader); the route answers `503`.
pub async fn build_admin_endpoint_health_status_payload<H: EndpointHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    lookback_hours: u64,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() || !state.data().has_request_candidate_reader() {
        return None;
    }

    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    let since_unix_secs = now_unix_secs.saturating_sub(lookback_hours * 3600);

    let providers = state
        .list_provider_catalog_providers(true)
        .await
        .ok()
        .unwrap_or_default();
    let provider_ids = providers
        .iter()
        .map(|provider| provider.id.clone())
        .collect::<Vec<_>>();
    let active_endpoints = if provider_ids.is_empty() {
        Vec::new()
    } else {
        state
            .list_provider_catalog_endpoints_by_provider_ids(&provider_ids)
            .await
            .ok()
            .unwrap_or_default()
            .into_iter()
            .filter(|endpoint| endpoint.is_active)
            .collect::<Vec<_>>()
    };

    let mut endpoint_ids_by_format = BTreeMap::<String, Vec<String>>::new();
    let mut endpoint_to_format = BTreeMap::<String, String>::new();
    let mut provider_ids_by_format = BTreeMap::<String, BTreeSet<String>>::new();
    let mut active_provider_formats = BTreeSet::<(String, String)>::new();
    let provider_type_by_id = providers
        .iter()
        .map(|provider| (provider.id.clone(), provider.provider_type.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut active_endpoints_by_provider = BTreeMap::<String, Vec<_>>::new();
    for endpoint in active_endpoints {
        endpoint_to_format.insert(endpoint.id.clone(), endpoint.api_format.clone());
        endpoint_ids_by_format
            .entry(endpoint.api_format.clone())
            .or_default()
            .push(endpoint.id.clone());
        provider_ids_by_format
            .entry(endpoint.api_format.clone())
            .or_default()
            .insert(endpoint.provider_id.clone());
        active_provider_formats.insert((endpoint.provider_id.clone(), endpoint.api_format.clone()));
        active_endpoints_by_provider
            .entry(endpoint.provider_id.clone())
            .or_default()
            .push(endpoint);
    }
    let all_endpoint_ids = endpoint_to_format.keys().cloned().collect::<Vec<_>>();

    let mut total_keys_by_format = BTreeMap::<String, BTreeSet<String>>::new();
    let mut active_keys_by_format = BTreeMap::<String, BTreeSet<String>>::new();
    let mut health_scores_by_format = BTreeMap::<String, Vec<f64>>::new();
    if !provider_ids.is_empty() {
        let keys = state
            .data()
            .list_provider_catalog_key_summaries_by_provider_ids(&provider_ids)
            .await
            .ok()
            .unwrap_or_default();
        for key in keys {
            let provider_type = provider_type_by_id
                .get(&key.provider_id)
                .map(String::as_str)
                .unwrap_or("");
            let endpoints = active_endpoints_by_provider
                .get(&key.provider_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            for api_format in provider_key_effective_api_formats(&key, provider_type, endpoints) {
                if !active_provider_formats.contains(&(key.provider_id.clone(), api_format.clone()))
                {
                    continue;
                }
                total_keys_by_format
                    .entry(api_format.clone())
                    .or_default()
                    .insert(key.id.clone());
                if key.is_active
                    && !is_provider_key_circuit_open_at(&key, &api_format, now_unix_secs)
                {
                    let key_health_score =
                        provider_key_health_score(&key, &api_format).unwrap_or(1.0);
                    active_keys_by_format
                        .entry(api_format.clone())
                        .or_default()
                        .insert(key.id.clone());
                    health_scores_by_format
                        .entry(api_format)
                        .or_default()
                        .push(key_health_score);
                }
            }
        }
    }

    let timeline_rows = state
        .data()
        .aggregate_finalized_request_candidate_timeline_by_endpoint_ids_since(
            &all_endpoint_ids,
            since_unix_secs,
            now_unix_secs,
            ENDPOINT_HEALTH_TIMELINE_SEGMENTS,
        )
        .await
        .ok()
        .unwrap_or_default();
    let mut timeline_by_format =
        BTreeMap::<String, BTreeMap<u32, PublicHealthTimelineBucket>>::new();
    for row in timeline_rows {
        let Some(api_format) = endpoint_to_format.get(&row.endpoint_id) else {
            continue;
        };
        // The bucket is keyed by *format*, so its `endpoint_id` field carries the
        // format name — the console groups by the key, and the field is only read
        // for display.
        let bucket = timeline_by_format
            .entry(api_format.clone())
            .or_default()
            .entry(row.segment_idx)
            .or_insert_with(|| PublicHealthTimelineBucket {
                endpoint_id: api_format.clone(),
                segment_idx: row.segment_idx,
                total_count: 0,
                success_count: 0,
                failed_count: 0,
                min_created_at: None,
                max_created_at: None,
            });
        bucket.total_count += row.total_count;
        bucket.success_count += row.success_count;
        bucket.failed_count += row.failed_count;
        bucket.min_created_at = match (bucket.min_created_at, row.min_created_at) {
            (Some(left), Some(right)) => Some(left.min(right)),
            (None, Some(right)) => Some(right),
            (left, None) => left,
        };
        bucket.max_created_at = match (bucket.max_created_at, row.max_created_at) {
            (Some(left), Some(right)) => Some(left.max(right)),
            (None, Some(right)) => Some(right),
            (left, None) => left,
        };
    }

    let mut payload = endpoint_ids_by_format
        .into_iter()
        .map(|(api_format, endpoint_ids)| {
            let empty_timeline = BTreeMap::new();
            let timeline_source = timeline_by_format.get(&api_format).unwrap_or(&empty_timeline);
            let (timeline, time_range_start, time_range_end) =
                public_views::build_public_health_timeline(
                    timeline_source,
                    ENDPOINT_HEALTH_TIMELINE_SEGMENTS,
                );
            let timeline_details = public_views::build_public_health_timeline_details(
                timeline_source,
                since_unix_secs,
                now_unix_secs,
                ENDPOINT_HEALTH_TIMELINE_SEGMENTS,
                // Candidate buckets only: this view does not fold usage audits in.
                &[],
            );
            let healthy_count = timeline.iter().filter(|status| **status == "healthy").count();
            let warning_count = timeline.iter().filter(|status| **status == "warning").count();
            let unhealthy_count = timeline.iter().filter(|status| **status == "unhealthy").count();
            let known_count = healthy_count + warning_count + unhealthy_count;
            let total_keys = total_keys_by_format
                .get(&api_format)
                .map(BTreeSet::len)
                .unwrap_or(0);
            let health_score = if known_count > 0 {
                (healthy_count as f64 + warning_count as f64 * 0.8) / known_count as f64
            } else if let Some(scores) = health_scores_by_format.get(&api_format) {
                if scores.is_empty() {
                    if total_keys == 0 { 0.0 } else { 0.1 }
                } else {
                    scores.iter().copied().sum::<f64>() / scores.len() as f64
                }
            } else if total_keys == 0 {
                0.0
            } else {
                0.1
            };

            json!({
                "api_format": api_format.clone(),
                "display_name": public_views::api_format_display_name(&api_format),
                "health_score": health_score,
                "timeline": timeline,
                "timeline_details": timeline_details,
                "time_range_start": rfc3339_utc_opt(time_range_start),
                // The present branch renders the stored instant at its own
                // precision; the fallback renders a whole second.
                "time_range_end": time_range_end
                    .map(rfc3339_utc)
                    .or_else(|| UnixSecs::new(now_unix_secs).to_rfc3339()),
                "total_endpoints": endpoint_ids.len(),
                "total_keys": total_keys,
                "active_keys": active_keys_by_format.get(&api_format).map(BTreeSet::len).unwrap_or(0),
                "provider_count": provider_ids_by_format.get(&api_format).map(BTreeSet::len).unwrap_or(0),
            })
        })
        .collect::<Vec<_>>();

    payload.sort_by(|left, right| {
        let left_score = left
            .get("health_score")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0);
        let right_score = right
            .get("health_score")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0);
        right_score
            .partial_cmp(&left_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    Some(serde_json::Value::Array(payload))
}

/// The four counters the summary card renders, per entity kind.
///
/// Endpoint health is the row's own `health_score` (below `0.5` is unhealthy); key
/// health is "any format below `0.5`", because a key is only as healthy as its
/// worst format. `circuit_open` uses the scheduler's own clock-aware predicate, so
/// a circuit whose window has expired counts as closed even before anything
/// rewrites it.
///
/// `None` when the catalogue reader is not configured.
pub async fn build_admin_health_summary_payload<H: EndpointHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() {
        return None;
    }

    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    let providers = state
        .list_provider_catalog_providers(false)
        .await
        .ok()
        .unwrap_or_default();
    let provider_ids = providers
        .iter()
        .map(|provider| provider.id.clone())
        .collect::<Vec<_>>();
    let endpoints = if provider_ids.is_empty() {
        Vec::new()
    } else {
        state
            .list_provider_catalog_endpoints_by_provider_ids(&provider_ids)
            .await
            .ok()
            .unwrap_or_default()
    };
    let keys = if provider_ids.is_empty() {
        Vec::new()
    } else {
        state
            .data()
            .list_provider_catalog_key_summaries_by_provider_ids(&provider_ids)
            .await
            .ok()
            .unwrap_or_default()
    };

    let active_endpoints = endpoints
        .iter()
        .filter(|endpoint| endpoint.is_active)
        .count();
    let unhealthy_endpoints = endpoints
        .iter()
        .filter(|endpoint| endpoint.health_score < 0.5)
        .count();
    let active_keys = keys.iter().filter(|key| key.is_active).count();
    let unhealthy_keys = keys
        .iter()
        .filter(|key| {
            key.health_by_format
                .as_ref()
                .and_then(serde_json::Value::as_object)
                .map(|formats| {
                    formats.values().any(|health| {
                        health
                            .get("health_score")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or(1.0)
                            < 0.5
                    })
                })
                .unwrap_or(false)
        })
        .count();
    let circuit_open_keys = keys
        .iter()
        .filter(|key| any_provider_key_circuit_open_at(key, now_unix_secs))
        .count();

    Some(json!({
        "endpoints": {
            "total": endpoints.len(),
            "active": active_endpoints,
            "unhealthy": unhealthy_endpoints,
        },
        "keys": {
            "total": keys.len(),
            "active": active_keys,
            "unhealthy": unhealthy_keys,
            "circuit_open": circuit_open_keys,
        },
    }))
}
