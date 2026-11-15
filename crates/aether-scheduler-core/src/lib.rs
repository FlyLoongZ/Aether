mod affinity;
mod affinity_policy;
mod auth;
mod candidate;
pub mod candidate_runtime;
mod client_session_affinity;
mod health;
mod model;
mod order;
mod provider;
mod ranking;
mod request_candidate;
mod runtime_state;

pub use affinity::{
    build_scheduler_affinity_cache_key_for_api_key_id,
    build_scheduler_affinity_cache_key_for_api_key_id_with_client_session,
    build_scheduler_affinity_cache_key_for_api_key_id_with_client_session_and_scope,
    candidate_affinity_hash, candidate_key, matches_affinity_target, ClientSessionAffinity,
    SchedulerAffinityScope, SchedulerAffinityTarget,
};
pub use affinity_policy::{
    insert_scheduler_affinity_policy_report_context_field,
    scheduler_affinity_policy_context_from_report_context, SchedulerAffinityPolicyContext,
    SCHEDULER_AFFINITY_POLICY_REPORT_FIELD, SCHEDULER_AFFINITY_TTL,
};
pub use auth::{
    api_format_matches_allowed_value, auth_constraints_allow_api_format,
    auth_constraints_allow_model, auth_constraints_allow_model_with_model_directives,
    auth_constraints_allow_provider, provider_matches_allowed_value, SchedulerAuthConstraints,
};
pub use candidate::{
    auth_api_key_concurrency_limit_reached, candidate_is_selectable_with_runtime_state,
    candidate_runtime_skip_reason_with_state, candidate_supports_required_capability,
    collect_global_model_names_for_required_capability, enumerate_minimal_candidate_selection,
    enumerate_minimal_candidate_selection_with_model_directives,
    requested_capability_priority_for_candidate, CandidateRuntimeSelectabilityInput,
    EnumerateMinimalCandidateSelectionInput, SchedulerMinimalCandidateSelectionCandidate,
    SchedulerPriorityMode,
};
pub use candidate_runtime::row_selection::{
    auth_snapshot_constraints, enumerate_minimal_candidate_selection_with_required_capabilities,
    enumerate_minimal_candidate_selection_with_required_capabilities_for_request_operation,
    read_global_model_names_for_api_format, read_global_model_names_for_required_capability,
    read_requested_model_rows, resolve_reserved_global_model_name,
    MinimalCandidateSelectionRowSource, REQUESTED_MODEL_MAX_COLLECTED_ROWS,
};
pub use candidate_runtime::{
    is_auth_api_key_concurrency_limit_skip_reason, is_exact_all_skipped_by_auth_limit,
    list_selectable_candidates_for_required_capability_without_requested_model,
    list_selectable_candidates_for_required_capability_without_requested_model_with_auth_limit_signal,
    list_selectable_candidates_with_skip_reasons,
    list_selectable_candidates_with_skip_reasons_for_request_operation,
    list_selectable_enumerated_candidates_with_skip_reasons, select_with_auth_concurrency_wait,
    wait_for_auth_api_key_concurrency_retry, SchedulerSkippedCandidate,
    API_KEY_CONCURRENCY_LIMIT_SKIP_REASON, AUTH_API_KEY_CONCURRENCY_LIMIT_SKIP_REASON,
};
pub use client_session_affinity::{
    client_session_affinity_from_api_request, client_session_affinity_from_parts,
    client_session_affinity_from_report_context_value,
    client_session_affinity_report_context_value, client_session_scope_from_parts,
    client_session_scope_from_request, codex_session_id_from_request, value_at_map_path,
    value_at_path, ClientSessionScope, ClientSessionSignalSource, AETHER_AGENT_ID_HEADER,
    AETHER_SESSION_ID_HEADER, CLIENT_SESSION_AFFINITY_REPORT_CONTEXT_FIELD,
};
pub use health::{
    aggregate_provider_key_health_score, any_provider_key_circuit_open_at,
    count_recent_active_requests_for_api_key, count_recent_active_requests_for_provider,
    count_recent_active_requests_for_provider_key, count_recent_rpm_requests_for_provider_key,
    count_recent_rpm_requests_for_provider_key_since, effective_provider_key_health_score,
    effective_provider_key_rpm_limit, is_candidate_in_recent_failure_cooldown,
    is_provider_key_circuit_open, is_provider_key_circuit_open_at,
    provider_key_circuit_payload_is_active_open_at, provider_key_health_bucket,
    provider_key_health_score, provider_key_rpm_allows_request,
    provider_key_rpm_allows_request_since, ProviderKeyHealthBucket, PROVIDER_KEY_RPM_WINDOW_SECS,
};
pub use model::{
    candidate_model_names, extract_global_priority_for_format, matches_model_mapping,
    normalize_api_format, resolve_provider_model_name,
    resolve_provider_model_name_with_model_directives,
    resolve_provider_model_name_with_model_directives_and_request_operation,
    resolve_requested_global_model_name, resolve_requested_global_model_name_with_model_directives,
    resolve_requested_global_model_name_with_model_directives_and_request_operation,
    resolve_requested_global_model_name_with_reserved_global_model, row_supports_requested_model,
    row_supports_requested_model_with_model_directives,
    row_supports_requested_model_with_model_directives_and_request_operation,
    row_supports_requested_model_with_reserved_global_model, row_supports_required_capability,
    select_provider_model_name,
};
pub use order::{scheduler_priority_mode_as_str, SchedulerOrderingConfig, SchedulerSchedulingMode};
pub use provider::{build_provider_concurrent_limit_map, should_skip_provider_quota};
pub use ranking::{
    apply_scheduler_candidate_ranking, SchedulerRankableCandidate, SchedulerRankingContext,
    SchedulerRankingMode, SchedulerRankingOutcome, RANKING_REASON_CACHED_AFFINITY,
    RANKING_REASON_CROSS_FORMAT,
};
pub use request_candidate::{
    build_execution_request_candidate_seed, build_local_request_candidate_status_record,
    build_report_request_candidate_status_record, execution_error_details,
    finalize_execution_request_candidate_report_context, is_terminal_candidate_status,
    parse_request_candidate_report_context, request_candidate_instant,
    resolve_report_request_candidate_slot, LocalRequestCandidateStatusRecordInput,
    ReportRequestCandidateStatusRecordInput, SchedulerExecutionRequestCandidateSeed,
    SchedulerRequestCandidateReportContext, SchedulerRequestCandidateStatusUpdate,
    SchedulerResolvedReportRequestCandidateSlot,
};
pub use runtime_state::SchedulerRuntimeState;
