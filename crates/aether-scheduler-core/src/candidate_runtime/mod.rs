//! Candidate scheduling onto the row-source port.
//!
//! Formerly `apps/aether-gateway/src/scheduler/candidate/`. The seven files
//! that used to live there now sit here, next to — but deliberately separate
//! from — the pure [`crate::candidate`] vocabulary they are built on. The app
//! keeps only a re-export shim.

use self::selection::{
    collect_selectable_candidates_with_skip_reasons_and_ordering,
    collect_selectable_enumerated_candidates_with_skip_reasons,
};

use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::ResolvedAuthApiKeySnapshot;

use crate::{
    candidate_supports_required_capability, normalize_api_format, ClientSessionAffinity,
    SchedulerMinimalCandidateSelectionCandidate, SchedulerOrderingConfig, SchedulerRuntimeState,
};

pub mod affinity;
pub mod enumeration;
pub mod ranking;
pub mod resolution;
pub mod row_selection;
pub mod runtime;
pub mod selection;

pub use self::row_selection::{
    read_global_model_names_for_api_format, read_global_model_names_for_required_capability,
    MinimalCandidateSelectionRowSource,
};
pub use self::runtime::{
    select_with_auth_concurrency_wait, wait_for_auth_api_key_concurrency_retry,
};
pub use self::selection::{
    is_auth_api_key_concurrency_limit_skip_reason, is_exact_all_skipped_by_auth_limit,
    SchedulerSkippedCandidate, API_KEY_CONCURRENCY_LIMIT_SKIP_REASON,
    AUTH_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequiredCapabilityMatchMode {
    Compatible,
    Exclusive,
}

/// The form without a request operation.
///
/// Only the app's scheduler tests call this; it stays `pub` because those tests
/// live in the app crate, where `cfg(test)` on this crate is not set.
#[allow(clippy::too_many_arguments)]
pub async fn list_selectable_candidates_with_skip_reasons(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    require_streaming: bool,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    enable_model_directives: bool,
    ordering_config: SchedulerOrderingConfig,
) -> Result<
    (
        Vec<SchedulerMinimalCandidateSelectionCandidate>,
        Vec<SchedulerSkippedCandidate>,
    ),
    ContractError,
> {
    collect_selectable_candidates_with_skip_reasons_and_ordering(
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
        None,
        ordering_config,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn list_selectable_candidates_with_skip_reasons_for_request_operation(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    require_streaming: bool,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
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
    ContractError,
> {
    collect_selectable_candidates_with_skip_reasons_and_ordering(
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
}

#[allow(clippy::too_many_arguments)]
pub async fn list_selectable_enumerated_candidates_with_skip_reasons(
    runtime_state: &impl SchedulerRuntimeState,
    api_format: &str,
    global_model_name: &str,
    candidates: Vec<SchedulerMinimalCandidateSelectionCandidate>,
    required_capabilities: Option<&serde_json::Value>,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    ordering_config: SchedulerOrderingConfig,
) -> Result<
    (
        Vec<SchedulerMinimalCandidateSelectionCandidate>,
        Vec<SchedulerSkippedCandidate>,
    ),
    ContractError,
> {
    let priority_affinity_key = selection::scheduling_priority_affinity_key(
        auth_snapshot,
        client_session_affinity,
        ordering_config.scheduling_mode,
    );
    collect_selectable_enumerated_candidates_with_skip_reasons(
        runtime_state,
        api_format,
        global_model_name,
        candidates,
        required_capabilities,
        auth_snapshot,
        client_session_affinity,
        now_unix_secs,
        ordering_config,
        priority_affinity_key,
    )
    .await
}

/// The candidate list without the auth-limit signal.
///
/// Only the app's scheduler tests call this; it stays `pub` because those tests
/// live in the app crate, where `cfg(test)` on this crate is not set.
#[allow(clippy::too_many_arguments)]
pub async fn list_selectable_candidates_for_required_capability_without_requested_model(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    candidate_api_format: &str,
    required_capability: &str,
    require_streaming: bool,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    ordering_config: SchedulerOrderingConfig,
) -> Result<Vec<SchedulerMinimalCandidateSelectionCandidate>, ContractError> {
    Ok(
        list_selectable_candidates_for_required_capability_without_requested_model_with_auth_limit_signal(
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
        .await?
        .0,
    )
}

#[allow(clippy::too_many_arguments)]
pub async fn list_selectable_candidates_for_required_capability_without_requested_model_with_auth_limit_signal(
    selection_row_source: &(impl MinimalCandidateSelectionRowSource + Sync),
    runtime_state: &impl SchedulerRuntimeState,
    candidate_api_format: &str,
    required_capability: &str,
    require_streaming: bool,
    auth_snapshot: Option<&ResolvedAuthApiKeySnapshot>,
    client_session_affinity: Option<&ClientSessionAffinity>,
    now_unix_secs: u64,
    ordering_config: SchedulerOrderingConfig,
) -> Result<(Vec<SchedulerMinimalCandidateSelectionCandidate>, bool), ContractError> {
    let normalized_api_format = normalize_api_format(candidate_api_format);
    if normalized_api_format.is_empty() {
        return Ok((Vec::new(), false));
    }

    let capability_mode = required_capability_match_mode(required_capability);
    let model_names = match capability_mode {
        RequiredCapabilityMatchMode::Exclusive => {
            read_global_model_names_for_required_capability(
                selection_row_source,
                &normalized_api_format,
                required_capability,
                require_streaming,
                auth_snapshot,
            )
            .await
        }
        RequiredCapabilityMatchMode::Compatible => {
            read_global_model_names_for_api_format(
                selection_row_source,
                &normalized_api_format,
                require_streaming,
                auth_snapshot,
            )
            .await
        }
    }?;
    let required_capabilities = build_required_capabilities_object(required_capability);
    let mut all_attempts_blocked_by_auth_limit = !model_names.is_empty();

    for global_model_name in model_names {
        let (candidates, skipped_candidates) =
            collect_selectable_candidates_with_skip_reasons_and_ordering(
                selection_row_source,
                runtime_state,
                &normalized_api_format,
                &global_model_name,
                require_streaming,
                required_capabilities.as_ref(),
                auth_snapshot,
                client_session_affinity,
                now_unix_secs,
                false,
                None,
                ordering_config,
            )
            .await?;
        all_attempts_blocked_by_auth_limit &=
            is_exact_all_skipped_by_auth_limit(&candidates, &skipped_candidates);
        match capability_mode {
            RequiredCapabilityMatchMode::Exclusive => {
                let filtered = candidates
                    .into_iter()
                    .filter(|candidate| {
                        candidate_supports_required_capability(candidate, required_capability)
                    })
                    .collect::<Vec<_>>();
                if !filtered.is_empty() {
                    return Ok((filtered, false));
                }
            }
            RequiredCapabilityMatchMode::Compatible => {
                if candidates.is_empty() {
                    continue;
                }
                return Ok((candidates, false));
            }
        }
    }

    Ok((Vec::new(), all_attempts_blocked_by_auth_limit))
}

fn required_capability_match_mode(required_capability: &str) -> RequiredCapabilityMatchMode {
    match required_capability.trim().to_ascii_lowercase().as_str() {
        "cache_1h" | "context_1m" => RequiredCapabilityMatchMode::Compatible,
        _ => RequiredCapabilityMatchMode::Exclusive,
    }
}

fn build_required_capabilities_object(required_capability: &str) -> Option<serde_json::Value> {
    let required_capability = required_capability.trim();
    if required_capability.is_empty() {
        return None;
    }

    let mut capabilities = serde_json::Map::new();
    capabilities.insert(
        required_capability.to_string(),
        serde_json::Value::Bool(true),
    );
    Some(serde_json::Value::Object(capabilities))
}
