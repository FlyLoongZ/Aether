use aether_contracts::ExecutionPlan;
use base64::Engine as _;
use serde_json::{json, Value};

use crate::AppState;

mod adaptive;
mod attempt;
mod classifier;
mod codex_quota_breaker;
mod effects;
mod health;
mod oauth_error;
mod policy;
mod recovery;
mod report_effects;

pub(crate) use self::adaptive::{
    project_local_adaptive_rate_limit, project_local_adaptive_success,
};
pub(crate) use self::attempt::{
    attempt_identity_from_report_context, insert_pool_key_lease_report_context_fields,
    local_execution_candidate_metadata_from_report_context, next_same_key_retry_attempt,
    ExecutionAttemptIdentity, LocalExecutionCandidateMetadata, POOL_KEY_RETRY_INDEX_STRIDE,
    ROUTING_POOL_POLICY_OVERRIDE_REPORT_FIELD, SCHEDULER_AFFINITY_EPOCH_REPORT_FIELD,
};
pub(crate) use self::classifier::{
    classify_failure_disposition, classify_local_failover, local_failover_error_message,
    FailureDisposition, FailureRetryAction, FailureScope, FailureTokenAction,
    LocalFailoverClassification, LocalFailoverInput,
};
pub(crate) use self::codex_quota_breaker::{
    codex_account_id_from_headers, codex_model_quota_exhaustion_reset_at,
    codex_quota_breaker_blocks_candidate, codex_quota_exhaustion_reset_at,
    log_codex_quota_breaker_check_failure,
};
pub(crate) use self::effects::{
    apply_local_execution_effect, apply_local_stream_failure_effects,
    apply_local_stream_success_effects, release_local_pool_key_lease,
    release_pool_key_lease_from_report_context, spawn_local_oauth_success_effect,
    LocalAdaptiveRateLimitEffect, LocalAdaptiveSuccessEffect, LocalAttemptFailureEffect,
    LocalExecutionEffect, LocalExecutionEffectContext, LocalHealthFailureEffect,
    LocalHealthSuccessEffect, LocalOAuthInvalidationEffect, LocalOAuthSuccessEffect,
    LocalPoolErrorEffect, LocalStreamFailureEffect,
};
pub(crate) use self::health::{
    project_local_failure_health, project_local_key_circuit_closed,
    project_local_key_circuit_failure, project_local_success_health,
};
pub(crate) use self::oauth_error::{
    oauth_status_may_be_invalid, oauth_status_proves_access_token_invalid,
};
pub(crate) use self::policy::{
    append_local_failover_policy_to_value, codex_cyber_flag_passthrough_enabled,
    local_failover_policy_from_report_context, resolve_local_failover_policy,
    responses_websocket_adapter, routing_execution_policy_from_report_context, LocalFailoverPolicy,
    LocalFailoverRegexRule, ResponsesWebSocketAdapter, ROUTING_EXECUTION_POLICY_REPORT_FIELD,
};
pub(crate) use self::recovery::{
    analyze_local_failover, analyze_local_transport_error, apply_provider_failure_disposition,
    LocalFailoverAnalysis, LocalFailoverDecision, LocalTransportFailoverAnalysis,
};
#[cfg(test)]
pub(crate) use self::report_effects::clear_local_report_effect_caches_for_tests;
pub(crate) use self::report_effects::{
    apply_local_report_effect, store_local_gemini_file_mapping,
    sync_codex_websocket_quota_metadata, LocalReportEffect,
};

pub(crate) async fn resolve_local_failover_analysis_for_attempt(
    state: &AppState,
    plan: &ExecutionPlan,
    report_context: Option<&serde_json::Value>,
    status_code: u16,
    response_text: Option<&str>,
) -> LocalFailoverAnalysis {
    if attempt_identity_from_report_context(report_context).is_none() {
        return LocalFailoverAnalysis::use_default();
    }

    let policy = resolve_local_failover_policy(state, plan, report_context).await;
    let analysis =
        analyze_local_failover(&policy, LocalFailoverInput::new(status_code, response_text));
    apply_provider_failure_disposition(&plan.provider_api_format, status_code, analysis)
}

pub(crate) async fn resolve_local_transport_failover_analysis_for_attempt(
    state: &AppState,
    plan: &ExecutionPlan,
    report_context: Option<&serde_json::Value>,
) -> LocalTransportFailoverAnalysis {
    let policy = resolve_local_failover_policy(state, plan, report_context).await;
    analyze_local_transport_error(&policy)
}

#[cfg(test)]
pub(crate) use aether_dispatch_core::pure::mask_trace_header_value;
pub(crate) use aether_dispatch_core::pure::{
    build_local_error_flow_metadata, with_error_flow_report_context,
    with_upstream_response_report_context,
};

pub(crate) fn trace_upstream_response_body(
    body_json: Option<&Value>,
    body_bytes: &[u8],
) -> Option<Value> {
    if let Some(body_json) = body_json {
        return Some(limit_trace_upstream_response_body_json(body_json));
    }

    if body_bytes.is_empty() {
        return None;
    }

    if let Ok(text) = std::str::from_utf8(body_bytes) {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if let Ok(json_body) = serde_json::from_str::<Value>(text) {
            return Some(limit_trace_upstream_response_body_json(&json_body));
        }
        return Some(Value::String(limit_trace_upstream_response_text(text)));
    }

    Some(json!({
        "encoding": "base64",
        "data": base64::engine::general_purpose::STANDARD.encode(
            &body_bytes[..body_bytes.len().min(crate::MAX_ERROR_BODY_BYTES)]
        ),
        "truncated": body_bytes.len() > crate::MAX_ERROR_BODY_BYTES,
    }))
}

fn limit_trace_upstream_response_body_json(body_json: &Value) -> Value {
    let Ok(serialized) = serde_json::to_vec(body_json) else {
        return body_json.clone();
    };
    if serialized.len() <= crate::MAX_ERROR_BODY_BYTES {
        return body_json.clone();
    }
    Value::String(limit_trace_upstream_response_text(
        String::from_utf8_lossy(&serialized).as_ref(),
    ))
}

fn limit_trace_upstream_response_text(text: &str) -> String {
    let mut bytes = 0usize;
    let mut out = String::new();
    for ch in text.chars() {
        let len = ch.len_utf8();
        if bytes + len > crate::MAX_ERROR_BODY_BYTES {
            out.push_str("...[truncated]");
            return out;
        }
        bytes += len;
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::mask_trace_header_value;

    #[test]
    fn sensitive_header_masking_is_safe_for_unicode_values() {
        let masked = mask_trace_header_value("authorization", "令牌值-абвгдеж");
        assert!(masked.starts_with("令牌值-"));
        assert!(masked.contains("****"));
        assert!(masked.ends_with("гдеж"));
    }

    #[test]
    fn sensitive_header_masking_preserves_ascii_shape() {
        assert_eq!(
            mask_trace_header_value("x-api-key", "abcdefghijk"),
            "abcd****hijk"
        );
    }
}
