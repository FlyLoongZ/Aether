use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::ResolvedAuthApiKeySnapshot;
use aether_data_contracts::repository::candidates::StoredRequestCandidate;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use aether_provider_pool_policy::{
    pool as admin_provider_pool_pure, status as admin_provider_status_pure,
};
use chrono::{DateTime, Utc};
use std::time::Duration;
use tokio::time::Instant;

use crate::{
    auth_api_key_concurrency_limit_reached, build_provider_concurrent_limit_map,
    candidate_runtime_skip_reason_with_state, effective_provider_key_rpm_limit,
    should_skip_provider_quota, CandidateRuntimeSelectabilityInput,
    SchedulerMinimalCandidateSelectionCandidate, SchedulerRuntimeState,
};

pub struct CandidateRuntimeSelectionSnapshot {
    pub recent_candidates: Vec<StoredRequestCandidate>,
    pub provider_concurrent_limits: BTreeMap<String, usize>,
    pub provider_key_rpm_states: BTreeMap<String, StoredProviderCatalogKey>,
    pub pool_provider_ids: BTreeSet<String>,
    pub provider_quota_blocks_requests: BTreeMap<String, bool>,
    pub key_account_quota_exhausted: BTreeMap<String, bool>,
    pub key_oauth_invalid: BTreeMap<String, bool>,
    pub provider_key_rpm_reset_ats: BTreeMap<String, Option<u64>>,
}

pub async fn read_candidate_runtime_selection_snapshot(
    state: &(impl SchedulerRuntimeState + ?Sized),
    candidates: &[SchedulerMinimalCandidateSelectionCandidate],
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    now_unix_secs: u64,
) -> Result<CandidateRuntimeSelectionSnapshot, ContractError> {
    let provider_concurrent_limits = read_provider_concurrent_limits(state, candidates).await?;
    let provider_pool_state = read_provider_pool_state_map(state, candidates).await?;
    let pool_provider_ids = provider_pool_state
        .iter()
        .filter_map(|(provider_id, state)| state.pool_enabled.then_some(provider_id.clone()))
        .collect::<BTreeSet<_>>();
    let provider_key_rpm_states = read_provider_key_rpm_states(state, candidates).await?;
    let recent_candidates = if runtime_snapshot_requires_recent_candidates(
        auth_snapshot,
        &provider_concurrent_limits,
        &provider_key_rpm_states,
        now_unix_secs,
    ) {
        state.read_recent_request_candidates(128).await?
    } else {
        Vec::new()
    };
    let key_account_quota_exhausted = read_key_account_quota_exhaustion_map(
        candidates,
        &provider_key_rpm_states,
        &provider_pool_state,
    );
    let key_oauth_invalid =
        read_key_oauth_invalid_map(candidates, &provider_key_rpm_states, now_unix_secs);
    let provider_quota_blocks_requests =
        read_provider_quota_block_map(state, candidates, now_unix_secs).await?;
    let provider_key_rpm_reset_ats =
        read_provider_key_rpm_reset_at_map(state, candidates, now_unix_secs);

    Ok(CandidateRuntimeSelectionSnapshot {
        recent_candidates,
        provider_concurrent_limits,
        provider_key_rpm_states,
        pool_provider_ids,
        provider_quota_blocks_requests,
        key_account_quota_exhausted,
        key_oauth_invalid,
        provider_key_rpm_reset_ats,
    })
}

fn runtime_snapshot_requires_recent_candidates(
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    provider_concurrent_limits: &BTreeMap<String, usize>,
    provider_key_rpm_states: &BTreeMap<String, StoredProviderCatalogKey>,
    now_unix_secs: u64,
) -> bool {
    if auth_snapshot
        .and_then(|snapshot| snapshot.api_key_concurrent_limit)
        .is_some_and(|limit| limit > 0)
    {
        return true;
    }

    if provider_concurrent_limits.values().any(|limit| *limit > 0) {
        return true;
    }

    provider_key_rpm_states.values().any(|key| {
        key.concurrent_limit.is_some_and(|limit| limit > 0)
            || effective_provider_key_rpm_limit(key, now_unix_secs).is_some()
    })
}

pub fn auth_snapshot_concurrency_limit_reached(
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    snapshot: &CandidateRuntimeSelectionSnapshot,
    now_unix_secs: u64,
) -> bool {
    auth_snapshot_concurrency_limit(auth_snapshot).is_some_and(|(api_key_id, limit)| {
        auth_api_key_concurrency_limit_reached(
            &snapshot.recent_candidates,
            now_unix_secs,
            api_key_id,
            limit,
        )
    })
}

fn auth_snapshot_concurrency_limit(
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
) -> Option<(&str, usize)> {
    let snapshot = auth_snapshot?;
    let limit = usize::try_from(snapshot.api_key_concurrent_limit?).ok()?;
    (limit > 0).then_some((snapshot.api_key_id.as_str(), limit))
}

async fn read_auth_api_key_concurrency_limit_reached(
    state: &(impl SchedulerRuntimeState + ?Sized),
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    now_unix_secs: u64,
) -> Result<bool, ContractError> {
    let Some((api_key_id, limit)) = auth_snapshot_concurrency_limit(auth_snapshot) else {
        return Ok(false);
    };
    let recent_candidates = state.read_recent_request_candidates(128).await?;
    Ok(auth_api_key_concurrency_limit_reached(
        &recent_candidates,
        now_unix_secs,
        api_key_id,
        limit,
    ))
}

/// A retry always rebuilds candidates, including at the deadline. Only the
/// intervening polls omit catalog, quota and ranking work while auth is blocked.
///
/// `now_unix_secs` is injected rather than read: this crate has no clock, and
/// the caller already owns the instant the request is being scheduled at.
pub async fn wait_for_auth_api_key_concurrency_retry(
    state: &(impl SchedulerRuntimeState + ?Sized),
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    now_unix_secs: u64,
    deadline: Instant,
    poll_interval: Duration,
) -> Result<bool, ContractError> {
    if Instant::now() >= deadline {
        return Ok(false);
    }
    let poll_interval = poll_interval.max(Duration::from_millis(1));
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        tokio::time::sleep(poll_interval.min(remaining)).await;
        if Instant::now() >= deadline
            || !read_auth_api_key_concurrency_limit_reached(state, auth_snapshot, now_unix_secs)
                .await?
        {
            return Ok(true);
        }
    }
}

/// Retries `select` until it stops reporting an auth-concurrency block.
///
/// `E` is the caller's error type: the selection closure and this loop live in
/// different crates, so the loop only requires that the caller's error can be
/// built from [`ContractError`] (the error this crate speaks). That keeps the
/// app's `GatewayError` flowing through the closure unchanged while the waiting
/// and the poll loop stay here.
pub async fn select_with_auth_concurrency_wait<T, E, Select, Selection>(
    state: &(impl SchedulerRuntimeState + ?Sized),
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    now_unix_secs: u64,
    wait_timeout: Duration,
    poll_interval: Duration,
    mut select: Select,
) -> Result<T, E>
where
    Select: FnMut(u64) -> Selection,
    Selection: Future<Output = Result<(T, bool), E>>,
    E: From<ContractError>,
{
    let deadline = Instant::now() + wait_timeout;
    loop {
        let (result, auth_limit_blocked) = select(now_unix_secs).await?;
        if !auth_limit_blocked
            || !wait_for_auth_api_key_concurrency_retry(
                state,
                auth_snapshot,
                now_unix_secs,
                deadline,
                poll_interval,
            )
            .await?
        {
            return Ok(result);
        }
    }
}

pub fn current_candidate_runtime_skip_reason(
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
    snapshot: &CandidateRuntimeSelectionSnapshot,
    now_unix_secs: u64,
) -> Option<&'static str> {
    let pool_group = snapshot
        .pool_provider_ids
        .contains(candidate.provider_id.as_str());
    let provider_quota_blocks_requests = snapshot
        .provider_quota_blocks_requests
        .get(candidate.provider_id.as_str())
        .copied()
        .unwrap_or(false);
    let rpm_reset_at = (!pool_group)
        .then(|| {
            snapshot
                .provider_key_rpm_reset_ats
                .get(candidate.key_id.as_str())
                .copied()
                .flatten()
        })
        .flatten();

    candidate_runtime_skip_reason_with_state(CandidateRuntimeSelectabilityInput {
        candidate,
        recent_candidates: &snapshot.recent_candidates,
        provider_concurrent_limits: &snapshot.provider_concurrent_limits,
        provider_key_rpm_states: &snapshot.provider_key_rpm_states,
        now_unix_secs,
        provider_quota_blocks_requests,
        account_quota_exhausted: !pool_group
            && snapshot
                .key_account_quota_exhausted
                .get(candidate.key_id.as_str())
                .copied()
                .unwrap_or(false),
        oauth_invalid: !pool_group
            && snapshot
                .key_oauth_invalid
                .get(candidate.key_id.as_str())
                .copied()
                .unwrap_or(false),
        enforce_key_circuit_breaker: !pool_group,
        rpm_reset_at,
    })
}

pub async fn read_provider_concurrent_limits(
    state: &(impl SchedulerRuntimeState + ?Sized),
    candidates: &[SchedulerMinimalCandidateSelectionCandidate],
) -> Result<BTreeMap<String, usize>, ContractError> {
    let provider_ids = candidates
        .iter()
        .map(|candidate| candidate.provider_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if provider_ids.is_empty() {
        return Ok(BTreeMap::new());
    }

    let providers = state
        .read_provider_catalog_providers_by_ids(&provider_ids)
        .await?;
    Ok(build_provider_concurrent_limit_map(providers))
}

pub async fn read_provider_key_rpm_states(
    state: &(impl SchedulerRuntimeState + ?Sized),
    candidates: &[SchedulerMinimalCandidateSelectionCandidate],
) -> Result<BTreeMap<String, StoredProviderCatalogKey>, ContractError> {
    let key_ids = candidates
        .iter()
        .map(|candidate| candidate.key_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if key_ids.is_empty() {
        return Ok(BTreeMap::new());
    }

    let keys = state.read_provider_catalog_keys_by_ids(&key_ids).await?;
    Ok(keys
        .into_iter()
        .map(|key| (key.id.clone(), key))
        .collect::<BTreeMap<_, _>>())
}

async fn read_provider_quota_block_map(
    state: &(impl SchedulerRuntimeState + ?Sized),
    candidates: &[SchedulerMinimalCandidateSelectionCandidate],
    now_unix_secs: u64,
) -> Result<BTreeMap<String, bool>, ContractError> {
    let provider_ids = candidates
        .iter()
        .map(|candidate| candidate.provider_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let mut quota_blocks = BTreeMap::new();

    for provider_id in provider_ids {
        let blocks_requests = state
            .read_provider_quota_snapshot(&provider_id)
            .await?
            .as_ref()
            .is_some_and(|quota| should_skip_provider_quota(quota, now_unix_secs));
        quota_blocks.insert(provider_id, blocks_requests);
    }

    Ok(quota_blocks)
}

#[derive(Debug, Clone, Copy, Default)]
struct ProviderPoolState {
    pool_enabled: bool,
    skip_exhausted_accounts: bool,
    reserve_minimum_quota: bool,
}

async fn read_provider_pool_state_map(
    state: &(impl SchedulerRuntimeState + ?Sized),
    candidates: &[SchedulerMinimalCandidateSelectionCandidate],
) -> Result<BTreeMap<String, ProviderPoolState>, ContractError> {
    let provider_ids = candidates
        .iter()
        .map(|candidate| candidate.provider_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if provider_ids.is_empty() {
        return Ok(BTreeMap::new());
    }

    let providers = state
        .read_provider_catalog_providers_by_ids(&provider_ids)
        .await?;
    Ok(providers
        .into_iter()
        .map(|provider| {
            let pool_advanced = provider
                .config
                .as_ref()
                .and_then(|value| value.get("pool_advanced"));
            let skip_exhausted_accounts = pool_advanced
                .and_then(serde_json::Value::as_object)
                .and_then(|value| value.get("ignore_exhausted_accounts"))
                .and_then(serde_json::Value::as_bool)
                .map(|ignore| !ignore)
                .unwrap_or(true);
            let reserve_minimum_quota = pool_advanced
                .and_then(serde_json::Value::as_object)
                .and_then(|value| value.get("reserve_minimum_quota"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            (
                provider.id,
                ProviderPoolState {
                    pool_enabled: pool_advanced.is_some(),
                    skip_exhausted_accounts,
                    reserve_minimum_quota,
                },
            )
        })
        .collect())
}

fn read_key_account_quota_exhaustion_map(
    candidates: &[SchedulerMinimalCandidateSelectionCandidate],
    provider_key_rpm_states: &BTreeMap<String, StoredProviderCatalogKey>,
    provider_pool_state: &BTreeMap<String, ProviderPoolState>,
) -> BTreeMap<String, bool> {
    candidates
        .iter()
        .map(|candidate| {
            let exhausted = provider_key_rpm_states
                .get(candidate.key_id.as_str())
                .is_some_and(|key| {
                    let account_exhausted =
                        admin_provider_pool_pure::admin_pool_key_model_quota_exhausted(
                            key,
                            candidate.provider_type.as_str(),
                            candidate.selected_provider_model_name.as_str(),
                        )
                        .unwrap_or_else(|| {
                            admin_provider_pool_pure::admin_pool_key_account_quota_exhausted(
                                key,
                                candidate.provider_type.as_str(),
                            )
                        });
                    let hard_blocked =
                        admin_provider_pool_pure::admin_pool_key_model_quota_hard_blocked(
                            key,
                            candidate.provider_type.as_str(),
                            candidate.selected_provider_model_name.as_str(),
                        );
                    let pool_state = provider_pool_state
                        .get(candidate.provider_id.as_str())
                        .copied()
                        .unwrap_or_default();
                    let reserve_reached = pool_state.reserve_minimum_quota
                        && admin_provider_pool_pure::admin_pool_key_minimum_quota_reached(
                            key,
                            candidate.provider_type.as_str(),
                            Some(candidate.selected_provider_model_name.as_str()),
                        );
                    hard_blocked
                        || reserve_reached
                        || (pool_state.skip_exhausted_accounts && account_exhausted)
                });
            (candidate.key_id.clone(), exhausted)
        })
        .collect()
}

fn read_key_oauth_invalid_map(
    candidates: &[SchedulerMinimalCandidateSelectionCandidate],
    provider_key_rpm_states: &BTreeMap<String, StoredProviderCatalogKey>,
    now_unix_secs: u64,
) -> BTreeMap<String, bool> {
    candidates
        .iter()
        .map(|candidate| {
            let oauth_invalid = provider_key_rpm_states
                .get(candidate.key_id.as_str())
                .is_some_and(|key| {
                    key_requires_oauth_reauth(key, candidate.provider_type.as_str(), now_unix_secs)
                });
            (candidate.key_id.clone(), oauth_invalid)
        })
        .collect()
}

fn key_requires_oauth_reauth(
    key: &StoredProviderCatalogKey,
    provider_type: &str,
    now_unix_secs: u64,
) -> bool {
    if !key.auth_type.trim().eq_ignore_ascii_case("oauth") {
        return false;
    }

    let invalid_reason = key
        .oauth_invalid_reason
        .as_deref()
        .map(str::trim)
        .unwrap_or_default();
    if !invalid_reason.is_empty() {
        return oauth_invalid_reason_blocks_scheduling(
            key,
            provider_type,
            invalid_reason,
            now_unix_secs,
        );
    }

    false
}

fn oauth_invalid_reason_blocks_scheduling(
    key: &StoredProviderCatalogKey,
    provider_type: &str,
    invalid_reason: &str,
    now_unix_secs: u64,
) -> bool {
    let trimmed_reason = invalid_reason.trim();

    let account_state = admin_provider_status_pure::resolve_pool_account_state(
        Some(provider_type),
        key.upstream_metadata.as_ref(),
        Some(trimmed_reason),
    );
    if account_state.blocked
        && !account_state.recoverable
        && account_state
            .code
            .as_deref()
            .is_some_and(oauth_account_state_code_is_hard_block)
    {
        return true;
    }

    if oauth_invalid_reason_has_tag(trimmed_reason, "[REFRESH_FAILED]") {
        return oauth_access_token_expired(key, now_unix_secs);
    }

    false
}

fn oauth_invalid_reason_has_tag(reason: &str, tag: &str) -> bool {
    reason
        .lines()
        .map(str::trim)
        .any(|line| line.starts_with(tag))
}

fn oauth_access_token_expired(key: &StoredProviderCatalogKey, now_unix_secs: u64) -> bool {
    let now = if now_unix_secs == 0 {
        Utc::now()
    } else {
        i64::try_from(now_unix_secs)
            .ok()
            .and_then(|secs| DateTime::<Utc>::from_timestamp(secs, 0))
            .unwrap_or_else(Utc::now)
    };
    key.expires_at
        .is_none_or(|expires_at| expires_at == DateTime::<Utc>::UNIX_EPOCH || expires_at <= now)
}

fn oauth_account_state_code_is_hard_block(code: &str) -> bool {
    matches!(
        code.trim().to_ascii_lowercase().as_str(),
        "account_banned"
            | "account_suspended"
            | "account_disabled"
            | "workspace_deactivated"
            | "account_forbidden"
            | "account_blocked"
            | "account_verification"
            | "oauth_token_invalid"
    )
}

fn read_provider_key_rpm_reset_at_map(
    state: &(impl SchedulerRuntimeState + ?Sized),
    candidates: &[SchedulerMinimalCandidateSelectionCandidate],
    now_unix_secs: u64,
) -> BTreeMap<String, Option<u64>> {
    candidates
        .iter()
        .map(|candidate| {
            (
                candidate.key_id.clone(),
                state.provider_key_rpm_reset_at(candidate.key_id.as_str(), now_unix_secs),
            )
        })
        .collect::<BTreeMap<_, _>>()
}

#[cfg(test)]
mod reserve_minimum_quota_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reserve_minimum_quota_is_independent_of_skip_exhausted_accounts() {
        let candidate = SchedulerMinimalCandidateSelectionCandidate {
            provider_id: "provider-codex".to_string(),
            provider_name: "codex".to_string(),
            provider_type: "codex".to_string(),
            provider_priority: 0,
            endpoint_id: "endpoint-codex".to_string(),
            endpoint_api_format: "openai:responses".to_string(),
            key_id: "key-codex".to_string(),
            key_name: "codex".to_string(),
            key_auth_type: "oauth".to_string(),
            key_internal_priority: 0,
            key_global_priority_for_format: None,
            key_capabilities: None,
            model_id: "model-codex".to_string(),
            global_model_id: "global-model-codex".to_string(),
            global_model_name: "gpt-5".to_string(),
            selected_provider_model_name: "gpt-5".to_string(),
            supports_streaming: true,
            mapping_matched_model: None,
        };
        let mut key = StoredProviderCatalogKey::new(
            candidate.key_id.clone(),
            candidate.provider_id.clone(),
            "codex".to_string(),
            "oauth".to_string(),
            None,
            true,
        )
        .expect("key should build");
        for reserve_enabled in [false, true] {
            for used_percent in [99.0, 98.0] {
                key.upstream_metadata =
                    Some(json!({"codex": {"primary_used_percent": used_percent}}));
                let exhausted = read_key_account_quota_exhaustion_map(
                    std::slice::from_ref(&candidate),
                    &BTreeMap::from([(key.id.clone(), key.clone())]),
                    &BTreeMap::from([(
                        candidate.provider_id.clone(),
                        ProviderPoolState {
                            pool_enabled: true,
                            reserve_minimum_quota: reserve_enabled,
                            skip_exhausted_accounts: false,
                        },
                    )]),
                );
                assert_eq!(
                    exhausted.get(&key.id),
                    Some(&(reserve_enabled && used_percent >= 99.0))
                );
            }
        }
    }
}
