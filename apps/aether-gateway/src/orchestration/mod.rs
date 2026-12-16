//! The provider-failure orchestration layer: a thin shim over `aether-gateway-orchestration`.
//!
//! Effect application, quota projection, failover classification and policy resolution live in
//! [`aether_gateway_orchestration`]. What is left here is the part that has to know about this
//! process: the re-exports, so `crate::orchestration::…` call sites did not move;
//! `impl OrchestrationHost for AppState` ([`host`]), the single place that says this process is
//! the orchestration host; and the parts of the suite that construct `AppState` and drive it
//! through the process's in-memory catalog and runtime stores ([`tests`], [`effects`]).
//!
//! Only the twelve capabilities on
//! [`aether_gateway_orchestration::host::OrchestrationHost`] stayed. Everything the effects reach
//! through `AppState::data` or `AppState::runtime_state` became a `data()` / `runtime()` call
//! inside the crate, so the trait never learned those names.

pub(crate) mod host;

#[cfg(test)]
mod effects;
#[cfg(test)]
mod tests;

pub(crate) use aether_gateway_orchestration::{
    resolve_local_failover_analysis_for_attempt,
    resolve_local_transport_failover_analysis_for_attempt, trace_upstream_response_body,
};

pub(crate) use aether_gateway_orchestration::attempt::{
    attempt_identity_from_report_context, local_execution_candidate_metadata_from_report_context,
    next_same_key_retry_attempt, ExecutionAttemptIdentity, LocalExecutionCandidateMetadata,
    POOL_KEY_RETRY_INDEX_STRIDE,
};
pub(crate) use aether_gateway_orchestration::classifier::classify_local_failover;
pub(crate) use aether_gateway_orchestration::codex_quota_breaker::{
    codex_account_id_from_headers, codex_model_quota_exhaustion_reset_at,
    codex_quota_breaker_blocks_candidate, codex_quota_exhaustion_reset_at,
    log_codex_quota_breaker_check_failure,
};
pub(crate) use aether_gateway_orchestration::effects::{
    apply_local_execution_effect, apply_local_stream_failure_effects,
    apply_local_stream_success_effects, release_local_pool_key_lease,
    release_pool_key_lease_from_report_context, spawn_local_oauth_success_effect,
    LocalAdaptiveRateLimitEffect, LocalAdaptiveSuccessEffect, LocalAttemptFailureEffect,
    LocalExecutionEffect, LocalExecutionEffectContext, LocalHealthFailureEffect,
    LocalHealthSuccessEffect, LocalOAuthInvalidationEffect, LocalOAuthSuccessEffect,
    LocalPoolErrorEffect, LocalStreamFailureEffect,
};
pub(crate) use aether_gateway_orchestration::policy::{
    append_local_failover_policy_to_value, local_failover_policy_from_report_context,
    resolve_local_failover_policy, responses_websocket_adapter,
    routing_execution_policy_from_report_context, LocalFailoverPolicy, ResponsesWebSocketAdapter,
};
pub(crate) use aether_gateway_orchestration::recovery::LocalFailoverDecision;
// Only the app's own suite calls this; the crate's `test` cfg is not the app's,
// so the function itself is unconditional and the gate belongs here.
#[cfg(test)]
pub(crate) use aether_gateway_orchestration::report_effects::clear_local_report_effect_caches_for_tests;
pub(crate) use aether_gateway_orchestration::report_effects::{
    apply_local_report_effect, sync_codex_websocket_quota_metadata,
};

// Only the app's tests name these: the crate-internal equivalents are what the
// moved code calls, but `execution_runtime/fallback.rs` and this family's own
// test tree still spell them through this shim.
#[cfg(test)]
pub(crate) use aether_gateway_orchestration::classifier::LocalFailoverClassification;
#[cfg(test)]
pub(crate) use aether_gateway_orchestration::policy::LocalFailoverRegexRule;
