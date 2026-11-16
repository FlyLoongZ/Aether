//! One provider's `/health-monitor` view: recent per-endpoint attempt history.
//!
//! `None` means "cannot answer": no provider catalog reader, no candidate
//! reader, or no such provider. The route renders all three as the family's
//! `404` naming the provider, because from the console they are the same
//! question — "can I see this provider's health".
//!
//! The window is read newest-first with a per-endpoint cap, then re-sorted
//! oldest-first for display. Reading `per_endpoint_limit * endpoints` rows in
//! one query and splitting them locally keeps the whole view to one read; a
//! per-endpoint query would be N round trips for a page the console polls.

use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_contracts::{rfc3339_utc, UnixSecs};
use aether_data_contracts::repository::candidates::{
    sanitize_request_candidate_error_type, RequestCandidateStatus, StoredRequestCandidate,
};
use chrono::{DateTime, Utc};
use serde_json::json;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// The wire label of one candidate status.
///
/// Copied from `handlers/public::catalog_helpers` rather than reached: the
/// public catalog surface is the gateway's, and this view is the only admin
/// caller of the mapping. The two must stay identical — both render the same
/// `request_candidates.status` vocabulary.
fn request_candidate_status_label(status: RequestCandidateStatus) -> &'static str {
    match status {
        RequestCandidateStatus::Available => "available",
        RequestCandidateStatus::Unused => "unused",
        RequestCandidateStatus::Pending => "pending",
        RequestCandidateStatus::Streaming => "streaming",
        RequestCandidateStatus::Success => "success",
        RequestCandidateStatus::Failed => "failed",
        RequestCandidateStatus::Cancelled => "cancelled",
        RequestCandidateStatus::Skipped => "skipped",
    }
}

/// The newest instant a candidate can be attributed to: it finished, else it
/// started, else it was created. Always present because `created_at` is.
fn request_candidate_event_at(candidate: &StoredRequestCandidate) -> DateTime<Utc> {
    candidate
        .finished_at
        .or(candidate.started_at)
        .unwrap_or(candidate.created_at)
}

pub async fn build_admin_provider_health_monitor_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    lookback_hours: u64,
    per_endpoint_limit: usize,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() || !state.data().has_request_candidate_reader() {
        return None;
    }

    let provider = state
        .read_provider_catalog_providers_by_ids(&[provider_id.to_string()])
        .await
        .ok()
        .and_then(|mut providers| providers.drain(..).next())?;
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let since_unix_secs = now_unix_secs.saturating_sub(lookback_hours * 3600);

    let mut endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
        .await
        .ok()
        .unwrap_or_default();
    endpoints.sort_by(|left, right| {
        left.api_format
            .cmp(&right.api_format)
            .then_with(|| left.id.cmp(&right.id))
    });

    if endpoints.is_empty() {
        return Some(json!({
            "provider_id": provider.id,
            "provider_name": provider.name,
            "generated_at": UnixSecs::new(now_unix_secs).to_rfc3339(),
            "endpoints": [],
        }));
    }

    let endpoint_ids = endpoints
        .iter()
        .map(|endpoint| endpoint.id.clone())
        .collect::<Vec<_>>();
    let fetch_limit = per_endpoint_limit
        .saturating_mul(endpoint_ids.len())
        .max(per_endpoint_limit);
    let attempts = state
        .data()
        .list_finalized_request_candidates_by_endpoint_ids_since(
            &endpoint_ids,
            since_unix_secs,
            fetch_limit,
        )
        .await
        .ok()
        .unwrap_or_default();

    let mut attempts_by_endpoint = BTreeMap::<String, Vec<StoredRequestCandidate>>::new();
    for candidate in attempts {
        let Some(endpoint_id) = candidate.endpoint_id.clone() else {
            continue;
        };
        attempts_by_endpoint
            .entry(endpoint_id)
            .or_default()
            .push(candidate);
    }

    for candidates in attempts_by_endpoint.values_mut() {
        candidates.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| right.id.cmp(&left.id))
        });
        candidates.truncate(per_endpoint_limit);
        candidates.sort_by(|left, right| {
            request_candidate_event_at(left)
                .cmp(&request_candidate_event_at(right))
                .then_with(|| left.id.cmp(&right.id))
        });
    }

    let endpoints = endpoints
        .into_iter()
        .map(|endpoint| {
            let candidates = attempts_by_endpoint
                .remove(&endpoint.id)
                .unwrap_or_default();
            let success_count = candidates
                .iter()
                .filter(|candidate| candidate.status == RequestCandidateStatus::Success)
                .count();
            let failed_count = candidates
                .iter()
                .filter(|candidate| candidate.status == RequestCandidateStatus::Failed)
                .count();
            let skipped_count = candidates
                .iter()
                .filter(|candidate| candidate.status == RequestCandidateStatus::Skipped)
                .count();
            let total_attempts = candidates.len();
            let success_rate = if total_attempts > 0 {
                success_count as f64 / total_attempts as f64
            } else {
                1.0
            };
            let last_event_at = candidates
                .last()
                .map(|candidate| rfc3339_utc(request_candidate_event_at(candidate)));
            let events = candidates
                .into_iter()
                .filter_map(|candidate| {
                    Some(json!({
                        "timestamp": rfc3339_utc(request_candidate_event_at(&candidate)),
                        "status": request_candidate_status_label(candidate.status),
                        "status_code": candidate.status_code,
                        "latency_ms": candidate.latency_ms,
                        "error_type": sanitize_request_candidate_error_type(candidate.error_type),
                        "error_message": serde_json::Value::Null,
                    }))
                })
                .collect::<Vec<_>>();

            json!({
                "endpoint_id": endpoint.id,
                "api_format": endpoint.api_format,
                "is_active": endpoint.is_active,
                "total_attempts": total_attempts,
                "success_count": success_count,
                "failed_count": failed_count,
                "skipped_count": skipped_count,
                "success_rate": success_rate,
                "last_event_at": last_event_at,
                "events": events,
            })
        })
        .collect::<Vec<_>>();

    Some(json!({
        "provider_id": provider.id,
        "provider_name": provider.name,
        "generated_at": UnixSecs::new(now_unix_secs).to_rfc3339(),
        "endpoints": endpoints,
    }))
}
