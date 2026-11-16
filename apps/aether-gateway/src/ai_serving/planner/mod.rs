use crate::ai_serving::{AiExecutionDecision, AiExecutionPlanPayload, GatewayControlDecision};
use crate::{AppState, GatewayError};

mod antigravity;
mod candidate_affinity_cache;
mod candidate_materialization;
mod candidate_metadata;
mod candidate_preparation;
mod candidate_ranking;
mod candidate_resolution;
mod candidate_source;
mod candidate_transport_ranking_facts;
mod decision;
mod decision_input;
mod materialization_policy;
mod passthrough;
mod pool_scheduler;
mod redaction;
mod runtime_miss;
mod specialized;
mod standard;
mod state;

// The pure half of the planner now lives in `aether-ai-planner`. Re-exporting
// the modules themselves keeps every `crate::ai_serving::planner::common::…` /
// `…::report_context::…` / `…::request_gzip::…` / `…::pool_scores::…` path in
// the app working unchanged.
pub(crate) use aether_ai_planner::{
    common, plan_builders, pool_scores, report_context, request_gzip, route, spec_metadata,
};

pub(crate) use self::candidate_materialization::LocalExecutionAttemptSource;
pub(crate) use self::candidate_resolution::{
    candidate_auth_channel_skip_reason, read_candidate_transport_snapshot,
    EligibleLocalExecutionCandidate, LocalExecutionCandidateKind, SkippedLocalExecutionCandidate,
};
pub(crate) use self::passthrough::{
    build_local_same_format_stream_attempt_source, build_local_same_format_sync_attempt_source,
    maybe_build_pinned_stream_local_same_format_provider_decision_payload,
};
#[cfg(test)]
pub(crate) use self::pool_scores::provider_key_pool_score_id;
pub(crate) use self::pool_scores::{
    build_provider_key_pool_score_upsert, provider_key_pool_score_scope,
};
pub(crate) use self::redaction::resolve_provider_chat_pii_redaction;
pub(crate) use self::request_gzip::resolve_transport_request_encoding_policy;
#[cfg(test)]
pub(crate) use self::runtime_miss::apply_local_runtime_candidate_terminal_reason;
pub(crate) use self::runtime_miss::record_local_runtime_candidate_skip_reason;
pub(crate) use self::specialized::{
    build_local_gemini_files_stream_attempt_source_for_kind,
    build_local_gemini_files_sync_attempt_source_for_kind,
    build_local_image_stream_attempt_source_for_kind,
    build_local_image_sync_attempt_source_for_kind,
    set_local_openai_image_execution_exhausted_diagnostic,
};
pub(crate) use self::standard::{
    build_local_openai_chat_stream_attempt_source_for_kind,
    build_local_openai_chat_sync_attempt_source_for_kind,
    build_local_openai_responses_stream_attempt_source_for_kind,
    build_local_openai_responses_sync_attempt_source_for_kind,
    build_local_stream_attempt_source as build_standard_family_stream_attempt_source,
    build_local_sync_attempt_source as build_standard_family_sync_attempt_source,
    codex_model_capabilities_for_transport, maybe_build_responses_websocket_decision,
    openai_responses_reasoning_replay_policy, set_local_openai_chat_execution_exhausted_diagnostic,
    ResponsesWebSocketBodyNormalization, ResponsesWebSocketDecision,
    ResponsesWebSocketPinnedCandidate,
};
pub(crate) use self::state::{
    GatewayAuthApiKeySnapshot, GatewayProviderTransportSnapshot, LocalResolvedOAuthRequestAuth,
    PlannerAppState,
};
#[cfg(test)]
pub(crate) use aether_ai_planner::plan_builders::{
    build_gemini_stream_plan_from_decision, build_gemini_sync_plan_from_decision,
    build_openai_responses_sync_plan_from_decision, build_passthrough_sync_plan_from_decision,
};
pub(crate) use aether_ai_planner::plan_builders::{
    build_openai_responses_stream_plan_from_decision, build_standard_stream_plan_from_decision,
    build_standard_sync_plan_from_decision,
};
pub(crate) use aether_ai_planner::route::is_matching_stream_request as planner_is_matching_stream_request;
pub(crate) use aether_ai_serving::extract_ai_pool_sticky_session_token as extract_pool_sticky_session_token;
pub(crate) use aether_ai_serving::{
    build_ai_execution_decision_response, AiExecutionDecisionResponseParts,
    CandidateFailureDiagnostic,
};

pub(crate) async fn maybe_build_stream_decision_payload(
    state: &AppState,
    parts: &http::request::Parts,
    trace_id: &str,
    decision: &GatewayControlDecision,
    body_json: &serde_json::Value,
    body_base64: Option<&str>,
) -> Result<Option<AiExecutionDecision>, GatewayError> {
    decision::maybe_build_stream_decision_payload(
        state,
        parts,
        trace_id,
        decision,
        body_json,
        body_base64,
    )
    .await
}

pub(crate) async fn maybe_build_sync_plan_payload(
    state: &AppState,
    parts: &http::request::Parts,
    trace_id: &str,
    decision: &GatewayControlDecision,
    body_json: &serde_json::Value,
    body_base64: Option<&str>,
    body_is_empty: bool,
) -> Result<Option<AiExecutionPlanPayload>, GatewayError> {
    decision::maybe_build_sync_plan_payload_impl(
        state,
        parts,
        trace_id,
        decision,
        body_json,
        body_base64,
        body_is_empty,
    )
    .await
}

pub(crate) async fn maybe_build_stream_plan_payload(
    state: &AppState,
    parts: &http::request::Parts,
    trace_id: &str,
    decision: &GatewayControlDecision,
    body_json: &serde_json::Value,
    body_base64: Option<&str>,
) -> Result<Option<AiExecutionPlanPayload>, GatewayError> {
    decision::maybe_build_stream_plan_payload_impl(
        state,
        parts,
        trace_id,
        decision,
        body_json,
        body_base64,
    )
    .await
}
