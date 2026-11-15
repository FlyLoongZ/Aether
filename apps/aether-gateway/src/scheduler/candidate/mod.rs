//! Candidate scheduling: the app-side shim.
//!
//! The implementation lives in `aether_scheduler_core::candidate_runtime`. What
//! stays here is the app boundary, and only that:
//!
//! - the `GatewayError` adapters — the core crate speaks
//!   [`aether_contracts::ContractError`], and these entry points are called from
//!   `ai_serving`/`handlers`, whose call sites keep the app's error type;
//! - the clock reading, passed in as a plain `now` argument so the core stays
//!   free of ambient time;
//! - the tests, which need app types (`AppState`, `GatewayDataState`, the
//!   planner's fixtures) and therefore cannot move.
//!
//! Everything a caller outside this directory names is listed below, in the same
//! shape it had before the move.

use std::future::Future;
use std::time::Duration;

use aether_scheduler_core::{
    ClientSessionAffinity, SchedulerMinimalCandidateSelectionCandidate, SchedulerOrderingConfig,
    SchedulerRuntimeState,
};
use tokio::time::Instant;

use crate::data::auth::GatewayAuthApiKeySnapshot;
use crate::data::candidate_selection::MinimalCandidateSelectionRowSource;
use crate::GatewayError;

pub(crate) use aether_scheduler_core::SchedulerSkippedCandidate;
pub(crate) use aether_scheduler_core::{
    is_auth_api_key_concurrency_limit_skip_reason, is_exact_all_skipped_by_auth_limit,
    AUTH_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON,
};

// Only the in-directory tests reach for the affinity cache key builder; the
// scheduler itself uses the core's copy internally.
#[cfg(test)]
pub(crate) use aether_scheduler_core::candidate_runtime::affinity::build_scheduler_affinity_cache_key;

#[cfg(test)]
pub(crate) use aether_scheduler_core::{
    candidate_model_names, matches_model_mapping, resolve_provider_model_name,
    select_provider_model_name,
};

#[cfg(test)]
mod tests;

/// Rebuilds candidates on every retry, waiting between attempts while the
/// caller's auth concurrency limit is reached.
///
/// The core loop is error-type generic so this closure can keep returning
/// `GatewayError`; the timestamp comes from the app's clock on each entry.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn select_with_auth_concurrency_wait<T, Select, Selection>(
    state: &(impl SchedulerRuntimeState + ?Sized),
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    now_unix_secs: u64,
    wait_timeout: Duration,
    poll_interval: Duration,
    select: Select,
) -> Result<T, GatewayError>
where
    Select: FnMut(u64) -> Selection,
    Selection: Future<Output = Result<(T, bool), GatewayError>>,
{
    aether_scheduler_core::select_with_auth_concurrency_wait::<T, GatewayError, _, _>(
        state,
        auth_snapshot,
        now_unix_secs,
        wait_timeout,
        poll_interval,
        select,
    )
    .await
}

pub(crate) async fn wait_for_auth_api_key_concurrency_retry(
    state: &(impl SchedulerRuntimeState + ?Sized),
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    deadline: Instant,
    poll_interval: Duration,
) -> Result<bool, GatewayError> {
    aether_scheduler_core::wait_for_auth_api_key_concurrency_retry(
        state,
        auth_snapshot,
        crate::clock::current_unix_secs(),
        deadline,
        poll_interval,
    )
    .await
    .map_err(GatewayError::from)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn list_selectable_candidates_with_skip_reasons_for_request_operation(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    require_streaming: bool,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    enable_model_directives: bool,
    request_operation: Option<&str>,
    ordering_config: SchedulerOrderingConfig,
) -> Result<
    (
        Vec<SchedulerMinimalCandidateSelectionCandidate>,
        Vec<SchedulerSkippedCandidate>,
    ),
    GatewayError,
> {
    aether_scheduler_core::list_selectable_candidates_with_skip_reasons_for_request_operation(
        selection_row_source,
        runtime_state,
        api_format,
        global_model_name,
        require_streaming,
        required_capabilities,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        enable_model_directives,
        request_operation,
        ordering_config,
    )
    .await
    .map_err(GatewayError::from)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn list_selectable_enumerated_candidates_with_skip_reasons(
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    candidates: Vec<SchedulerMinimalCandidateSelectionCandidate>,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    ordering_config: SchedulerOrderingConfig,
) -> Result<
    (
        Vec<SchedulerMinimalCandidateSelectionCandidate>,
        Vec<SchedulerSkippedCandidate>,
    ),
    GatewayError,
> {
    aether_scheduler_core::list_selectable_enumerated_candidates_with_skip_reasons(
        runtime_state,
        api_format,
        global_model_name,
        candidates,
        required_capabilities,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        ordering_config,
    )
    .await
    .map_err(GatewayError::from)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn list_selectable_candidates_for_required_capability_without_requested_model_with_auth_limit_signal(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    candidate_api_format: &str,
    required_capability: &str,
    require_streaming: bool,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    ordering_config: SchedulerOrderingConfig,
) -> Result<(Vec<SchedulerMinimalCandidateSelectionCandidate>, bool), GatewayError> {
    aether_scheduler_core::list_selectable_candidates_for_required_capability_without_requested_model_with_auth_limit_signal(
        selection_row_source,
        runtime_state,
        candidate_api_format,
        required_capability,
        require_streaming,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        ordering_config,
    )
    .await
    .map_err(GatewayError::from)
}

/// Test-only harness the app's scheduler tests call without a request
/// operation.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn list_selectable_candidates_with_skip_reasons(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    require_streaming: bool,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    enable_model_directives: bool,
    ordering_config: SchedulerOrderingConfig,
) -> Result<
    (
        Vec<SchedulerMinimalCandidateSelectionCandidate>,
        Vec<SchedulerSkippedCandidate>,
    ),
    GatewayError,
> {
    aether_scheduler_core::list_selectable_candidates_with_skip_reasons(
        selection_row_source,
        runtime_state,
        api_format,
        global_model_name,
        require_streaming,
        required_capabilities,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        enable_model_directives,
        ordering_config,
    )
    .await
    .map_err(GatewayError::from)
}

/// Test-only harness asserting the candidate list without the auth-limit
/// signal.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn list_selectable_candidates_for_required_capability_without_requested_model(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    candidate_api_format: &str,
    required_capability: &str,
    require_streaming: bool,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    ordering_config: SchedulerOrderingConfig,
) -> Result<Vec<SchedulerMinimalCandidateSelectionCandidate>, GatewayError> {
    aether_scheduler_core::list_selectable_candidates_for_required_capability_without_requested_model(
        selection_row_source,
        runtime_state,
        candidate_api_format,
        required_capability,
        require_streaming,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        ordering_config,
    )
    .await
    .map_err(GatewayError::from)
}

/// Test-only harness: enumerate-then-select with explicit scenario inputs.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn select_minimal_candidate(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    require_streaming: bool,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    enable_model_directives: bool,
    ordering_config: SchedulerOrderingConfig,
) -> Result<Option<SchedulerMinimalCandidateSelectionCandidate>, GatewayError> {
    aether_scheduler_core::candidate_runtime::selection::select_minimal_candidate(
        selection_row_source,
        runtime_state,
        api_format,
        global_model_name,
        require_streaming,
        required_capabilities,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        enable_model_directives,
        ordering_config,
    )
    .await
    .map_err(GatewayError::from)
}

/// Test-only harness: the selectable list without skip reasons.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn collect_selectable_candidates(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    require_streaming: bool,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    enable_model_directives: bool,
    ordering_config: SchedulerOrderingConfig,
) -> Result<Vec<SchedulerMinimalCandidateSelectionCandidate>, GatewayError> {
    aether_scheduler_core::candidate_runtime::selection::collect_selectable_candidates(
        selection_row_source,
        runtime_state,
        api_format,
        global_model_name,
        require_streaming,
        required_capabilities,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        enable_model_directives,
        ordering_config,
    )
    .await
    .map_err(GatewayError::from)
}

/// Test-only harness: the selectable list paired with its skip reasons, at the
/// default ordering configuration's request-operation form.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn collect_selectable_candidates_with_skip_reasons(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    require_streaming: bool,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&GatewayAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    enable_model_directives: bool,
    request_operation: Option<&str>,
) -> Result<
    (
        Vec<SchedulerMinimalCandidateSelectionCandidate>,
        Vec<SchedulerSkippedCandidate>,
    ),
    GatewayError,
> {
    aether_scheduler_core::candidate_runtime::selection::collect_selectable_candidates_with_skip_reasons(
        selection_row_source,
        runtime_state,
        api_format,
        global_model_name,
        require_streaming,
        required_capabilities,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        enable_model_directives,
        request_operation,
    )
    .await
    .map_err(GatewayError::from)
}
