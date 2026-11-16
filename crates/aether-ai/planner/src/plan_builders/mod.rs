use std::collections::BTreeMap;

pub use aether_ai_serving::{
    build_ai_execution_plan_from_decision, resolve_ai_passthrough_sync_request_body,
    take_ai_decision_plan_core, take_ai_non_empty_string as take_non_empty_string,
    take_ai_upstream_auth_pair, AiExecutionPlanFromDecisionParts,
};

use aether_ai_serving::augment_sync_report_context as augment_sync_report_context_impl;
pub use aether_ai_serving::{AiExecutionDecision, AiStreamAttempt, AiSyncAttempt};

/// A generic decision that never got an exact provider request is about to fall
/// back to plan building.
///
/// This wrapper, and the log it emits, moved here with its callers: the
/// fallback happens inside this module, so the warning belongs where it can see
/// the decision. The predicate itself is the serving crate's.
pub fn generic_decision_missing_exact_provider_request(payload: &AiExecutionDecision) -> bool {
    if !aether_ai_serving::generic_decision_missing_exact_provider_request(payload) {
        return false;
    }

    tracing::warn!(
        decision_kind = payload.decision_kind.as_deref().unwrap_or_default(),
        provider_api_format = payload.provider_api_format.as_deref().unwrap_or_default(),
        client_api_format = payload.client_api_format.as_deref().unwrap_or_default(),
        "gateway generic decision missing exact provider request; falling back to plan"
    );
    true
}
use aether_contracts::ContractError;

use gemini as gemini_builders;
use openai as openai_builders;
use passthrough as passthrough_builders;
use standard as standard_builders;

mod gemini;
mod openai;
mod passthrough;
mod standard;

pub use gemini_builders::{
    build_gemini_stream_plan_from_decision, build_gemini_sync_plan_from_decision,
};
pub use openai_builders::{
    build_openai_chat_stream_plan_from_decision, build_openai_chat_sync_plan_from_decision,
    build_openai_responses_stream_plan_from_decision,
    build_openai_responses_sync_plan_from_decision,
};
pub use passthrough_builders::{
    build_passthrough_stream_plan_from_decision, build_passthrough_sync_plan_from_decision,
};
pub use standard_builders::{
    build_standard_stream_plan_from_decision, build_standard_sync_plan_from_decision,
};

pub(super) fn augment_sync_report_context(
    report_context: Option<serde_json::Value>,
    provider_request_headers: &BTreeMap<String, String>,
    provider_request_body: &serde_json::Value,
) -> Result<Option<serde_json::Value>, ContractError> {
    augment_sync_report_context_impl(
        report_context,
        provider_request_headers,
        provider_request_body,
    )
    .map_err(|err| ContractError::Internal(err.to_string()))
}
