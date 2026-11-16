//! Provider-failure orchestration: local execution effects, report effects,
//! health and adaptive accounting, Codex quota breaking and the execution policy
//! classifier.
//!
//! Every module below is one file of the app's former `orchestration/` directory,
//! and the entry points that lived in its `mod.rs` live here. [`host`] carries the
//! capabilities that need the process.
//!
//! Anything fallible returns [`aether_contracts::ContractError`]: the app narrows
//! its own `GatewayError` once, in `impl OrchestrationHost for AppState`, so a
//! `Client { status, message }` it classified stays a client error and its detail
//! survives the boundary unchanged.

#![recursion_limit = "256"]

use aether_contracts::ExecutionPlan;
#[cfg(test)]
use aether_dispatch_core::pure::mask_trace_header_value;
use aether_gateway_execution::MAX_ERROR_BODY_BYTES;
use base64::Engine as _;
use serde_json::{json, Value};

pub mod adaptive;
pub mod attempt;
pub mod classifier;
pub mod codex_quota_breaker;
pub mod effects;
pub mod health;
pub mod host;
pub mod local_failover;
pub mod oauth_error;
pub mod policy;
pub mod recovery;
pub mod report_effects;

/// The test-only seams the gateway's own suite needs from this crate.
/// `effects/tests.rs` stayed in the app (it drives a real `AppState` and Redis)
/// and reaches helpers that are private to [`effects`] on purpose, so those
/// internals are re-exported here instead of widening the production API.
#[cfg(any(test, feature = "testkit"))]
pub mod test_support;

use host::OrchestrationHost;
use policy::resolve_local_failover_policy;
use recovery::{analyze_local_failover, apply_provider_failure_disposition, LocalFailoverAnalysis};

/// Resolve the failover policy for one attempt, classify `status_code`, and
/// apply the provider-failure disposition.
pub async fn resolve_local_failover_analysis_for_attempt<H: OrchestrationHost>(
    state: &H,
    plan: &ExecutionPlan,
    report_context: Option<&serde_json::Value>,
    status_code: u16,
    response_text: Option<&str>,
) -> LocalFailoverAnalysis {
    if attempt::attempt_identity_from_report_context(report_context).is_none() {
        return LocalFailoverAnalysis::use_default();
    }

    let policy = resolve_local_failover_policy(state, plan, report_context).await;
    let analysis = analyze_local_failover(
        &policy,
        classifier::LocalFailoverInput::new(status_code, response_text),
    );
    apply_provider_failure_disposition(&plan.provider_api_format, status_code, analysis)
}

/// Resolve the failover policy for one attempt and classify a transport error.
pub async fn resolve_local_transport_failover_analysis_for_attempt<H: OrchestrationHost>(
    state: &H,
    plan: &ExecutionPlan,
    report_context: Option<&serde_json::Value>,
) -> recovery::LocalTransportFailoverAnalysis {
    let policy = resolve_local_failover_policy(state, plan, report_context).await;
    recovery::analyze_local_transport_error(&policy)
}

/// The upstream response body as it may be traced: parsed JSON, a JSON string
/// for a JSON-encoded scalar, or a base64 envelope for anything else.
pub fn trace_upstream_response_body(body_json: Option<&Value>, body_bytes: &[u8]) -> Option<Value> {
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
            &body_bytes[..body_bytes.len().min(MAX_ERROR_BODY_BYTES)]
        ),
        "truncated": body_bytes.len() > MAX_ERROR_BODY_BYTES,
    }))
}

fn limit_trace_upstream_response_body_json(body_json: &Value) -> Value {
    let Ok(serialized) = serde_json::to_vec(body_json) else {
        return body_json.clone();
    };
    if serialized.len() <= MAX_ERROR_BODY_BYTES {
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
        if bytes + len > MAX_ERROR_BODY_BYTES {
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
