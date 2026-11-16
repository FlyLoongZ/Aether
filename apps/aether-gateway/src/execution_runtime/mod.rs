use serde_json::{Map, Value};

pub(crate) mod attempt_cancellation;
pub(crate) mod attempt_lifecycle;
mod client_response_headers;
mod constants;
pub(crate) mod direct_sync_glue;
mod exhaustion_fallback;
#[cfg(test)]
#[path = "fallback_tests.rs"]
mod fallback_tests;
mod kiro_web_search;
pub(crate) mod ndjson;
mod oauth_retry;
#[cfg(test)]
pub(crate) mod remote_compat;
#[cfg(test)]
#[path = "response_header_rules_tests.rs"]
mod response_header_rules_tests;
pub(crate) mod stream;
pub(crate) mod submission;
pub(crate) mod sync;
mod transport_failure;
mod transport_hooks;
pub(crate) mod upstream_execution_gate;

/// Compatibility surface for the direct upstream transport.
///
/// The transport itself moved to `aether-gateway-upstream-transport`.  This
/// module keeps the historical `crate::execution_runtime::transport::X` path
/// alive (a handful of call sites in `handlers`, `state`, and `executor` are
/// outside this module tree), forwarding both the moved transport items and the
/// app-side direct-sync glue that stayed behind.
pub(crate) mod transport {
    pub(crate) use super::direct_sync_glue::*;
    pub(crate) use aether_gateway_upstream_transport::transport::*;

    // The transport test tree stayed in the app: it builds `AppState`, uses the
    // app's frontdoor loop guard, and exercises the manual-proxy glue.  It is a
    // submodule of this inline module, so its `use super::{..}` keeps resolving
    // against the forwarded names above.
    #[cfg(test)]
    mod tests;
}

pub(crate) use self::client_response_headers::{
    prepare_client_response_headers, prepare_final_client_headers, ClientResponseBodyMode,
    ResponseHeaderContext,
};
pub(crate) use self::constants::{
    MAX_ERROR_BODY_BYTES, MAX_EXECUTION_STREAM_FRAME_LINE_BYTES, MAX_STREAM_BODY_CAPTURE_BYTES,
    MAX_STREAM_PREFETCH_BYTES, MAX_STREAM_PREFETCH_FRAMES,
};
pub(crate) use self::direct_sync_glue::{
    execute_sync_plan as execute_execution_runtime_sync_plan,
    execute_sync_plan_with_report_context as execute_execution_runtime_sync_plan_with_report_context,
};
pub(crate) use self::exhaustion_fallback::{
    build_exhaustion_fallback, ExhaustionFallbackCapture, ExhaustionFallbackInput,
};
pub(crate) use self::upstream_execution_gate::acquire_upstream_execution_gate;
pub(crate) use crate::orchestration::append_local_failover_policy_to_value;
pub(crate) use aether_ai_serving::AdaptationMode;
pub(crate) use aether_ai_serving::{ConversionMode, ExecutionStrategy};
pub(crate) use aether_dispatch_core::pure::LocalFailoverDecision;
pub(crate) use aether_gateway_upstream_transport::admission::{
    UpstreamExecutionGateProvider, UPSTREAM_EXECUTION_GATE_NAME,
};
pub(crate) use aether_gateway_upstream_transport::response_header_rules::{
    attach_provider_response_headers_to_report_context, endpoint_response_header_rules_from_config,
};
#[cfg(test)]
pub(crate) use aether_gateway_upstream_transport::DirectSyncExecutionRuntime;

pub(crate) fn ai_attempt_retry_scope_from_failure_disposition(
    disposition: aether_dispatch_core::pure::FailureDisposition,
) -> aether_ai_serving::AiAttemptRetryScope {
    use aether_ai_serving::AiAttemptRetryScope;
    use aether_dispatch_core::pure::{FailureRetryAction, FailureScope};

    match disposition.failure_scope {
        FailureScope::Credential | FailureScope::CredentialModel => AiAttemptRetryScope::Credential,
        FailureScope::Endpoint => AiAttemptRetryScope::Endpoint,
        FailureScope::Provider => AiAttemptRetryScope::Provider,
        FailureScope::None => match disposition.retry_action {
            FailureRetryAction::NextCredential => AiAttemptRetryScope::Credential,
            FailureRetryAction::NextEndpoint => AiAttemptRetryScope::Endpoint,
            FailureRetryAction::Stop | FailureRetryAction::NextCandidate => {
                AiAttemptRetryScope::Candidate
            }
        },
    }
}

#[cfg(test)]
mod retry_scope_tests {
    use aether_ai_serving::AiAttemptRetryScope;
    use aether_dispatch_core::pure::{classify_failure_disposition, LocalFailoverClassification};

    use super::ai_attempt_retry_scope_from_failure_disposition;

    #[test]
    fn anthropic_failure_scope_survives_runtime_mapping() {
        let retry_scope = |status_code| {
            ai_attempt_retry_scope_from_failure_disposition(classify_failure_disposition(
                "claude:messages",
                LocalFailoverClassification::RetryUpstreamFailure,
                status_code,
                true,
            ))
        };

        assert_eq!(retry_scope(429), AiAttemptRetryScope::Credential);
        assert_eq!(retry_scope(500), AiAttemptRetryScope::Endpoint);
        assert_eq!(retry_scope(529), AiAttemptRetryScope::Provider);
        assert_eq!(retry_scope(400), AiAttemptRetryScope::Candidate);
    }

    #[test]
    fn non_anthropic_retry_keeps_existing_candidate_order() {
        let disposition = classify_failure_disposition(
            "openai:chat",
            LocalFailoverClassification::RetryUpstreamFailure,
            429,
            true,
        );

        assert_eq!(
            ai_attempt_retry_scope_from_failure_disposition(disposition),
            AiAttemptRetryScope::Candidate
        );
        assert!(disposition.preserve_upstream_error);

        let without_exhaustion_passthrough = classify_failure_disposition(
            "openai:chat",
            LocalFailoverClassification::RetryUpstreamFailure,
            429,
            false,
        );
        assert_eq!(
            ai_attempt_retry_scope_from_failure_disposition(without_exhaustion_passthrough),
            AiAttemptRetryScope::Candidate
        );
        assert!(!without_exhaustion_passthrough.preserve_upstream_error);
    }
}
pub(crate) use aether_gateway_upstream_transport::stream_pump::build_direct_execution_frame_stream;
#[cfg(test)]
pub(crate) use aether_gateway_upstream_transport::DirectUpstreamStreamExecution;
pub(crate) use stream::execute_execution_runtime_stream_with_retry_scope;
pub(crate) use sync::execute_execution_runtime_sync_with_retry_scope;
pub(crate) use transport_failure::{
    build_transport_error_stop_response, client_message_for_error_type,
    client_message_for_execution_error_kind, mark_stream_candidate_watchdog_terminal_started,
    StreamCandidateWatchdogProgress,
};

pub(crate) fn append_execution_contract_fields(
    object: &mut Map<String, Value>,
    execution_strategy: ExecutionStrategy,
    conversion_mode: ConversionMode,
    client_contract: &str,
    provider_contract: &str,
) {
    object.insert(
        "execution_strategy".to_string(),
        Value::String(execution_strategy.as_str().to_string()),
    );
    object.insert(
        "conversion_mode".to_string(),
        Value::String(conversion_mode.as_str().to_string()),
    );
    object.insert(
        "client_contract".to_string(),
        Value::String(client_contract.to_string()),
    );
    object.insert(
        "provider_contract".to_string(),
        Value::String(provider_contract.to_string()),
    );
    let default_adaptation_mode = if execution_strategy == ExecutionStrategy::LocalCrossFormat
        || conversion_mode != ConversionMode::None
    {
        AdaptationMode::CrossFormat
    } else {
        AdaptationMode::NativeTransparent
    };
    object
        .entry("adaptation_mode".to_string())
        .or_insert_with(|| Value::String(default_adaptation_mode.as_str().to_string()));
}

pub(crate) fn append_execution_contract_fields_to_value(
    value: Value,
    execution_strategy: ExecutionStrategy,
    conversion_mode: ConversionMode,
    client_contract: &str,
    provider_contract: &str,
) -> Value {
    match value {
        Value::Object(mut object) => {
            append_execution_contract_fields(
                &mut object,
                execution_strategy,
                conversion_mode,
                client_contract,
                provider_contract,
            );
            Value::Object(object)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::{append_execution_contract_fields_to_value, ConversionMode, ExecutionStrategy};
    use serde_json::json;

    #[test]
    fn execution_contract_helper_appends_unified_fields() {
        let value = append_execution_contract_fields_to_value(
            json!({"provider_api_format": "gemini:generate_content"}),
            ExecutionStrategy::LocalCrossFormat,
            ConversionMode::Bidirectional,
            "openai:chat",
            "gemini:generate_content",
        );

        assert_eq!(value["execution_strategy"], "local_cross_format");
        assert_eq!(value["conversion_mode"], "bidirectional");
        assert_eq!(value["client_contract"], "openai:chat");
        assert_eq!(value["provider_contract"], "gemini:generate_content");
        assert_eq!(value["adaptation_mode"], "cross_format");
        assert_eq!(value["provider_api_format"], "gemini:generate_content");
    }
}
