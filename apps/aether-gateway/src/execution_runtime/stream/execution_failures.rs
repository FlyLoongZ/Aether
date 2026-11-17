use aether_ai_serving::AiAttemptRetryScope;
use aether_contracts::unix_time::current_unix_ms as current_request_candidate_unix_ms;
use aether_contracts::{ExecutionPlan, ExecutionTelemetry};
use aether_data_contracts::repository::candidates::RequestCandidateStatus;
use aether_dispatch_core::pure::{
    classify_failure_disposition, LocalFailoverAnalysis, LocalFailoverDecision,
};
use aether_scheduler_core::{request_candidate_instant, SchedulerRequestCandidateStatusUpdate};
use aether_usage_runtime::{
    build_sync_terminal_usage_payload_seed, build_terminal_usage_context_seed,
    report_failure::sync_analytics_context, submit_sync_report, GatewaySyncReportRequest,
};
use axum::body::Body;
use axum::http::Response;
use serde_json::Value;
use tracing::warn;

use crate::api::response::attach_control_metadata_headers;
use crate::execution_runtime::ai_attempt_retry_scope_from_failure_disposition;
use crate::execution_runtime::submission::{
    resolve_core_error_background_report_kind, submit_local_core_error_or_sync_finalize,
};
use crate::execution_runtime::{build_exhaustion_fallback, ExhaustionFallbackInput};
use crate::execution_runtime::{prepare_client_response_headers, ClientResponseBodyMode};
use crate::orchestration::{
    apply_local_execution_effect, resolve_local_failover_analysis_for_attempt,
    resolve_local_transport_failover_analysis_for_attempt, LocalAdaptiveRateLimitEffect,
    LocalAttemptFailureEffect, LocalExecutionEffect, LocalExecutionEffectContext,
    LocalHealthFailureEffect, LocalOAuthInvalidationEffect, LocalPoolErrorEffect,
};
use crate::request_candidate_runtime::record_report_request_candidate_status;
use crate::{AppState, GatewayError};
use aether_gateway_control::GatewayControlDecision;
pub(crate) use aether_gateway_execution::stream::failure_report::{
    build_stream_failure_from_execution_error, build_stream_failure_from_provider_error_body,
    build_stream_failure_report, build_stream_failure_sync_payload,
    build_stream_transport_failure_report, encode_bounded_stream_capture, StreamFailureDisposition,
    StreamFailureHandling, StreamFailureReport,
};
use aether_gateway_frontdoor::short_request_id;
use aether_request_diagnostics::attach_current_request_diagnostics_and_candidate_timing_to_report_context;

/// Prefetch failures build a JSON client error after the upstream response is
/// gone. Apply the same representation normalization and endpoint header rules
/// before the terminal response and usage capture are built.
async fn prepare_stream_failure_client_headers(
    state: &AppState,
    plan: &ExecutionPlan,
    payload: &mut GatewaySyncReportRequest,
) -> Result<(), GatewayError> {
    let response_body = payload
        .client_body_json
        .as_ref()
        .or(payload.body_json.as_ref());
    let headers = payload
        .client_headers
        .take()
        .unwrap_or_else(|| payload.provider_headers.clone());
    payload.client_headers = Some(
        prepare_client_response_headers(
            state,
            Some(plan),
            headers,
            ClientResponseBodyMode::RebuiltJson,
            response_body,
        )
        .await?,
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn build_stream_failure_fallback(
    state: &AppState,
    plan: &ExecutionPlan,
    decision: &GatewayControlDecision,
    trace_id: &str,
    request_id: &str,
    candidate_id: Option<&str>,
    payload: &GatewaySyncReportRequest,
    provider_headers: &std::collections::BTreeMap<String, String>,
    provider_body: &[u8],
    disposition: StreamFailureDisposition,
) -> Result<Response<Body>, GatewayError> {
    build_exhaustion_fallback(
        state,
        ExhaustionFallbackInput {
            plan,
            report_context: payload.report_context.as_ref(),
            trace_id,
            decision,
            status_code: disposition.client_status,
            provider_headers,
            provider_body,
            provider_body_json: payload.body_json.as_ref(),
            rebuild_client_body: disposition.rebuild_client_body,
            request_id: Some(request_id),
            candidate_id,
        },
    )
    .await
}

fn stream_failure_body_field<'a>(
    payload: &'a GatewaySyncReportRequest,
    field: &str,
) -> Option<&'a str> {
    payload
        .client_body_json
        .as_ref()
        .or(payload.body_json.as_ref())
        .and_then(|body_json| body_json.get("error"))
        .and_then(|value| value.get(field))
        .and_then(Value::as_str)
}

async fn record_stream_sync_failure(
    state: &AppState,
    plan: &ExecutionPlan,
    report_context: Option<&Value>,
    payload: &GatewaySyncReportRequest,
    candidate_status_code: Option<u16>,
    started_at_ms: Option<u64>,
    handling: StreamFailureHandling,
) -> LocalFailoverAnalysis {
    let error_type = stream_failure_body_field(payload, "type").unwrap_or("internal");
    let error_message = stream_failure_body_field(payload, "message").unwrap_or_default();
    let error_body = payload
        .body_json
        .as_ref()
        .and_then(|body_json| serde_json::to_string(body_json).ok());
    let failure_analysis = resolve_local_failover_analysis_for_attempt(
        state,
        plan,
        report_context,
        payload.status_code,
        error_body.as_deref(),
    )
    .await;
    if matches!(error_type, "first_byte_timeout" | "read_timeout") {
        apply_local_execution_effect(
            state,
            LocalExecutionEffectContext {
                plan,
                report_context,
            },
            LocalExecutionEffect::PoolStreamTimeout,
        )
        .await;
    }
    apply_local_execution_effect(
        state,
        LocalExecutionEffectContext {
            plan,
            report_context,
        },
        LocalExecutionEffect::AttemptFailure(LocalAttemptFailureEffect {
            status_code: payload.status_code,
            classification: failure_analysis.classification,
        }),
    )
    .await;
    apply_local_execution_effect(
        state,
        LocalExecutionEffectContext {
            plan,
            report_context,
        },
        LocalExecutionEffect::AdaptiveRateLimit(LocalAdaptiveRateLimitEffect {
            status_code: payload.status_code,
            classification: failure_analysis.classification,
            headers: Some(&payload.provider_headers),
        }),
    )
    .await;
    apply_local_execution_effect(
        state,
        LocalExecutionEffectContext {
            plan,
            report_context,
        },
        LocalExecutionEffect::HealthFailure(LocalHealthFailureEffect {
            status_code: payload.status_code,
            classification: failure_analysis.classification,
        }),
    )
    .await;
    apply_local_execution_effect(
        state,
        LocalExecutionEffectContext {
            plan,
            report_context,
        },
        LocalExecutionEffect::OauthInvalidation(LocalOAuthInvalidationEffect {
            status_code: payload.status_code,
            response_text: error_body.as_deref(),
        }),
    )
    .await;
    apply_local_execution_effect(
        state,
        LocalExecutionEffectContext {
            plan,
            report_context,
        },
        LocalExecutionEffect::PoolError(LocalPoolErrorEffect {
            status_code: payload.status_code,
            classification: failure_analysis.classification,
            headers: &payload.provider_headers,
            error_body: error_body.as_deref(),
        }),
    )
    .await;
    let retrying_next_candidate = matches!(
        failure_analysis.decision,
        LocalFailoverDecision::RetryNextCandidate
    );
    if !matches!(handling, StreamFailureHandling::HonorLocalFailover) || !retrying_next_candidate {
        crate::execution_runtime::mark_stream_candidate_watchdog_terminal_started();
        let analytics_context = sync_analytics_context(report_context, payload);
        let report_context_with_diagnostics =
            attach_current_request_diagnostics_and_candidate_timing_to_report_context(
                analytics_context.as_ref(),
                payload
                    .telemetry
                    .as_ref()
                    .and_then(|telemetry| telemetry.elapsed_ms),
                payload
                    .telemetry
                    .as_ref()
                    .and_then(|telemetry| telemetry.ttfb_ms),
            );
        let context_seed = build_terminal_usage_context_seed(
            plan,
            report_context_with_diagnostics
                .as_ref()
                .or(analytics_context.as_ref()),
        );
        let payload_seed = build_sync_terminal_usage_payload_seed(payload);
        state
            .usage_runtime
            .record_sync_terminal(
                state.usage_lifecycle_data_state().as_ref(),
                context_seed,
                payload_seed,
            )
            .await;
    }
    let terminal_unix_secs = current_request_candidate_unix_ms();
    record_report_request_candidate_status(
        state,
        report_context,
        SchedulerRequestCandidateStatusUpdate {
            status: RequestCandidateStatus::Failed,
            status_code: candidate_status_code,
            error_type: Some(error_type.to_string()),
            error_message: Some(error_message.to_string()),
            latency_ms: payload
                .telemetry
                .as_ref()
                .and_then(|telemetry| telemetry.elapsed_ms),
            started_at: Some(request_candidate_instant(
                started_at_ms.unwrap_or(terminal_unix_secs),
            )),
            finished_at: Some(request_candidate_instant(terminal_unix_secs)),
        },
    )
    .await;
    failure_analysis
}

#[allow(clippy::too_many_arguments)] // internal helper for prefetch error handling
pub(super) async fn handle_prefetch_provider_private_stream_error(
    state: &AppState,
    trace_id: &str,
    decision: &GatewayControlDecision,
    plan: &ExecutionPlan,
    report_context: Option<Value>,
    request_id: &str,
    candidate_id: Option<&str>,
    report_kind: &str,
    mut headers: std::collections::BTreeMap<String, String>,
    telemetry: Option<ExecutionTelemetry>,
    buffered_body: &[u8],
    upstream_status_code: u16,
    status_code: u16,
    body_json: Value,
    retry_scope_out: Option<&mut AiAttemptRetryScope>,
    retry_fallback_out: Option<&mut Option<Response<Body>>>,
) -> Result<Option<Response<Body>>, GatewayError> {
    let upstream_headers = headers.clone();
    headers.remove("content-encoding");
    headers.remove("content-length");
    headers.insert("content-type".to_string(), "application/json".to_string());

    let mut payload = GatewaySyncReportRequest {
        trace_id: trace_id.to_string(),
        report_kind: report_kind.to_string(),
        report_context,
        status_code,
        provider_headers: headers,
        client_headers: None,
        body_json: Some(body_json),
        client_body_json: None,
        body_base64: encode_bounded_stream_capture(buffered_body),
        telemetry,
    };
    prepare_stream_failure_client_headers(state, plan, &mut payload).await?;
    let failure_analysis = record_stream_sync_failure(
        state,
        plan,
        payload.report_context.as_ref(),
        &payload,
        Some(status_code),
        None,
        StreamFailureHandling::HonorLocalFailover,
    )
    .await;
    if matches!(
        failure_analysis.decision,
        LocalFailoverDecision::RetryNextCandidate
    ) {
        let failure_disposition = classify_failure_disposition(
            &plan.provider_api_format,
            failure_analysis.classification,
            status_code,
            failure_analysis.preserve_on_exhaustion,
        );
        if let Some(retry_scope) = retry_scope_out {
            *retry_scope = ai_attempt_retry_scope_from_failure_disposition(failure_disposition);
        }
        if failure_disposition.preserve_upstream_error {
            if let Some(retry_fallback) = retry_fallback_out {
                // A 2xx response has no upstream error status to pass through.
                // Keep the derived error status and rebuild the body in the
                // client protocol instead of returning a success status with
                // an SSE body.
                let (fallback_status_code, rebuild_client_body) = if upstream_status_code >= 400 {
                    (upstream_status_code, false)
                } else {
                    (status_code, true)
                };
                *retry_fallback = Some(
                    build_stream_failure_fallback(
                        state,
                        plan,
                        decision,
                        trace_id,
                        request_id,
                        candidate_id,
                        &payload,
                        &upstream_headers,
                        buffered_body,
                        StreamFailureDisposition {
                            client_status: fallback_status_code,
                            rebuild_client_body,
                        },
                    )
                    .await?,
                );
            }
        }
        warn!(
            event_name = "local_stream_candidate_retry_scheduled",
            log_type = "event",
            trace_id = %trace_id,
            request_id = %request_id,
            candidate_id = ?candidate_id,
            status_code,
            failover_classification = failure_analysis.classification.as_str(),
            "gateway local stream decision retrying next candidate after prefetched provider error"
        );
        return Ok(None);
    }

    let response =
        submit_local_core_error_or_sync_finalize(state, plan, trace_id, decision, payload).await?;
    Ok(Some(attach_control_metadata_headers(
        response,
        Some(request_id),
        candidate_id,
    )?))
}

#[allow(clippy::too_many_arguments)] // internal helper for prefetch error handling
pub(super) async fn handle_prefetch_stream_failure(
    state: &AppState,
    trace_id: &str,
    decision: &GatewayControlDecision,
    plan: &ExecutionPlan,
    report_context: Option<Value>,
    request_id: &str,
    candidate_id: Option<&str>,
    report_kind: &str,
    headers: std::collections::BTreeMap<String, String>,
    telemetry: Option<ExecutionTelemetry>,
    buffered_body: &[u8],
    candidate_started_unix_ms: u64,
    candidate_elapsed_ms: u64,
    failure: StreamFailureReport,
    retry_scope_out: Option<&mut AiAttemptRetryScope>,
    retry_fallback_out: Option<&mut Option<Response<Body>>>,
) -> Result<Option<Response<Body>>, GatewayError> {
    let transport_error = failure.transport_error;
    let stream_failure_disposition = failure.disposition();
    let candidate_status_code = failure.upstream_status_code;
    let honor_http_failover = failure.honor_http_failover;
    // Captured before `build_stream_failure_sync_payload` normalizes the header
    // map, so a preserved fallback can still see the provider's own
    // body-representation headers.
    let upstream_headers = headers.clone();
    let mut payload = build_stream_failure_sync_payload(
        trace_id,
        report_kind.to_string(),
        report_context,
        headers,
        telemetry,
        buffered_body,
        failure,
    );
    prepare_stream_failure_client_headers(state, plan, &mut payload).await?;
    if transport_error {
        let telemetry = payload.telemetry.get_or_insert(ExecutionTelemetry {
            ttfb_ms: None,
            elapsed_ms: None,
            upstream_bytes: None,
        });
        telemetry.elapsed_ms.get_or_insert(candidate_elapsed_ms);
        return handle_prefetch_transport_stream_failure(
            state,
            trace_id,
            decision,
            plan,
            request_id,
            candidate_id,
            payload,
            buffered_body,
            stream_failure_disposition,
            candidate_started_unix_ms,
            candidate_elapsed_ms,
            retry_scope_out,
            retry_fallback_out,
        )
        .await;
    }
    let honor_local_failover = honor_http_failover && retry_scope_out.is_some();
    let failure_analysis = record_stream_sync_failure(
        state,
        plan,
        payload.report_context.as_ref(),
        &payload,
        candidate_status_code,
        None,
        if honor_local_failover {
            StreamFailureHandling::HonorLocalFailover
        } else {
            StreamFailureHandling::Terminal
        },
    )
    .await;
    if honor_local_failover
        && matches!(
            failure_analysis.decision,
            LocalFailoverDecision::RetryNextCandidate
        )
    {
        let failure_disposition = classify_failure_disposition(
            &plan.provider_api_format,
            failure_analysis.classification,
            payload.status_code,
            failure_analysis.preserve_on_exhaustion,
        );
        if let Some(retry_scope) = retry_scope_out {
            *retry_scope = ai_attempt_retry_scope_from_failure_disposition(failure_disposition);
        }
        if failure_disposition.preserve_upstream_error {
            if let Some(retry_fallback) = retry_fallback_out {
                *retry_fallback = Some(
                    build_stream_failure_fallback(
                        state,
                        plan,
                        decision,
                        trace_id,
                        request_id,
                        candidate_id,
                        &payload,
                        &upstream_headers,
                        buffered_body,
                        stream_failure_disposition,
                    )
                    .await?,
                );
            }
        }
        warn!(
            event_name = "local_stream_candidate_retry_scheduled",
            log_type = "event",
            trace_id = %trace_id,
            request_id = %request_id,
            candidate_id = ?candidate_id,
            status_code = payload.status_code,
            failover_classification = failure_analysis.classification.as_str(),
            "gateway local stream decision retrying next candidate after prefetched execution error"
        );
        return Ok(None);
    }

    let response =
        submit_local_core_error_or_sync_finalize(state, plan, trace_id, decision, payload).await?;
    Ok(Some(attach_control_metadata_headers(
        response,
        Some(request_id),
        candidate_id,
    )?))
}

#[allow(clippy::too_many_arguments)]
async fn handle_prefetch_transport_stream_failure(
    state: &AppState,
    trace_id: &str,
    decision: &GatewayControlDecision,
    plan: &ExecutionPlan,
    request_id: &str,
    candidate_id: Option<&str>,
    payload: GatewaySyncReportRequest,
    buffered_body: &[u8],
    disposition: StreamFailureDisposition,
    candidate_started_unix_ms: u64,
    candidate_elapsed_ms: u64,
    retry_scope_out: Option<&mut AiAttemptRetryScope>,
    retry_fallback_out: Option<&mut Option<Response<Body>>>,
) -> Result<Option<Response<Body>>, GatewayError> {
    let error_type = stream_failure_body_field(&payload, "type").unwrap_or("internal");
    let error_message = stream_failure_body_field(&payload, "message").unwrap_or_default();
    if matches!(error_type, "first_byte_timeout" | "read_timeout") {
        apply_local_execution_effect(
            state,
            LocalExecutionEffectContext {
                plan,
                report_context: payload.report_context.as_ref(),
            },
            LocalExecutionEffect::PoolStreamTimeout,
        )
        .await;
    }

    let analysis = resolve_local_transport_failover_analysis_for_attempt(
        state,
        plan,
        payload.report_context.as_ref(),
    )
    .await;
    let retrying_next_candidate = retry_scope_out.is_some()
        && matches!(analysis.decision, LocalFailoverDecision::RetryNextCandidate);
    if !retrying_next_candidate {
        crate::execution_runtime::mark_stream_candidate_watchdog_terminal_started();
        let analytics_context = sync_analytics_context(payload.report_context.as_ref(), &payload);
        let report_context_with_diagnostics =
            attach_current_request_diagnostics_and_candidate_timing_to_report_context(
                analytics_context.as_ref(),
                payload
                    .telemetry
                    .as_ref()
                    .and_then(|telemetry| telemetry.elapsed_ms)
                    .or(Some(candidate_elapsed_ms)),
                payload
                    .telemetry
                    .as_ref()
                    .and_then(|telemetry| telemetry.ttfb_ms),
            );
        let context_seed = build_terminal_usage_context_seed(
            plan,
            report_context_with_diagnostics
                .as_ref()
                .or(analytics_context.as_ref()),
        );
        let payload_seed = build_sync_terminal_usage_payload_seed(&payload);
        state
            .usage_runtime
            .record_sync_terminal(
                state.usage_lifecycle_data_state().as_ref(),
                context_seed,
                payload_seed,
            )
            .await;
    }

    let terminal_unix_ms = current_request_candidate_unix_ms();
    record_report_request_candidate_status(
        state,
        payload.report_context.as_ref(),
        SchedulerRequestCandidateStatusUpdate {
            status: RequestCandidateStatus::Failed,
            status_code: Some(payload.status_code),
            error_type: Some(error_type.to_string()),
            error_message: Some(error_message.to_string()),
            latency_ms: payload
                .telemetry
                .as_ref()
                .and_then(|telemetry| telemetry.elapsed_ms)
                .or(Some(candidate_elapsed_ms)),
            started_at: Some(request_candidate_instant(candidate_started_unix_ms)),
            finished_at: Some(request_candidate_instant(terminal_unix_ms)),
        },
    )
    .await;

    if retrying_next_candidate {
        if let Some(retry_fallback) = retry_fallback_out {
            *retry_fallback = Some(
                build_stream_failure_fallback(
                    state,
                    plan,
                    decision,
                    trace_id,
                    request_id,
                    candidate_id,
                    &payload,
                    &payload.provider_headers,
                    buffered_body,
                    disposition,
                )
                .await?,
            );
        }
        if let Some(retry_scope) = retry_scope_out {
            *retry_scope = AiAttemptRetryScope::Candidate;
        }
        warn!(
            event_name = "local_stream_transport_retry_scheduled",
            log_type = "event",
            trace_id = %trace_id,
            request_id = %request_id,
            candidate_id = ?candidate_id,
            transport_classification = analysis.classification.as_str(),
            "gateway retrying next candidate after precommit transport failure"
        );
        return Ok(None);
    }

    let response =
        submit_local_core_error_or_sync_finalize(state, plan, trace_id, decision, payload).await?;
    Ok(Some(attach_control_metadata_headers(
        response,
        Some(request_id),
        candidate_id,
    )?))
}

pub(super) async fn submit_midstream_stream_failure(
    state: &AppState,
    trace_id: &str,
    plan: &ExecutionPlan,
    direct_stream_finalize_kind: Option<&str>,
    report_context: Option<Value>,
    headers: std::collections::BTreeMap<String, String>,
    telemetry: Option<ExecutionTelemetry>,
    buffered_body: &[u8],
    started_at_ms: u64,
    failure: StreamFailureReport,
) {
    let background_report_kind =
        direct_stream_finalize_kind.and_then(resolve_core_error_background_report_kind);
    let submit_background_report = background_report_kind.is_some();
    let report_kind =
        background_report_kind.unwrap_or_else(|| "execution_runtime_stream_error".to_string());

    let candidate_status_code = failure.upstream_status_code;
    let payload = build_stream_failure_sync_payload(
        trace_id,
        report_kind,
        report_context,
        headers,
        telemetry,
        buffered_body,
        failure,
    );
    record_stream_sync_failure(
        state,
        plan,
        payload.report_context.as_ref(),
        &payload,
        candidate_status_code,
        Some(started_at_ms),
        StreamFailureHandling::Terminal,
    )
    .await;
    if !submit_background_report {
        return;
    }
    if let Err(_err) = submit_sync_report(state, payload).await {
        let request_id = short_request_id(plan.request_id.as_str());
        warn!(
            event_name = "execution_report_submit_failed",
            log_type = "ops",
            trace_id = %trace_id,
            request_id = %request_id,
            candidate_id = ?plan.candidate_id,
            report_scope = "stream_failure",
            error_category = "stream_report_submit_failed",
            "gateway failed to submit sync execution report for terminal stream failure"
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::constants::REQUEST_ID_HEADER;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use aether_contracts::{
        ExecutionError, ExecutionErrorKind, ExecutionPhase, ExecutionPlan, RequestBody,
    };
    use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint;
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use serde_json::json;

    use super::{
        build_stream_failure_from_execution_error, build_stream_failure_from_provider_error_body,
        build_stream_failure_report, build_stream_failure_sync_payload,
        build_stream_transport_failure_report,
    };
    use aether_gateway_execution::stream::failure_report::encode_stream_capture_with_limit;
    use base64::Engine as _;

    #[test]
    fn failure_capture_encoding_defensively_caps_an_oversized_slice() {
        let encoded = encode_stream_capture_with_limit(b"abcdef", 3)
            .expect("bounded failure capture should be encoded");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("capture should be valid base64");

        assert_eq!(decoded, b"abc");
        assert!(encode_stream_capture_with_limit(b"abc", 0).is_none());
    }

    fn header_rules_test_plan(trace_id: &str) -> ExecutionPlan {
        ExecutionPlan {
            request_id: trace_id.to_string(),
            candidate_id: None,
            provider_name: Some("openai".to_string()),
            provider_id: "test-provider".to_string(),
            endpoint_id: "test-endpoint".to_string(),
            key_id: "test-key".to_string(),
            method: "POST".to_string(),
            url: "https://internal.gateway.invalid/v1/chat/completions".to_string(),
            headers: BTreeMap::from([(
                "authorization".to_string(),
                "Bearer internal-gateway".to_string(),
            )]),
            content_type: Some("application/json".to_string()),
            content_encoding: None,
            body: RequestBody::from_json(json!({})),
            stream: false,
            client_api_format: "openai:chat".to_string(),
            provider_api_format: "openai:chat".to_string(),
            model_name: Some("gpt-5".to_string()),
            proxy: None,
            transport_profile: None,
            timeouts: None,
        }
    }

    #[tokio::test]
    async fn prefetch_failure_client_headers_apply_endpoint_rules() {
        let plan = header_rules_test_plan("trace-prefetch-rules");
        let mut endpoint = StoredProviderCatalogEndpoint::new(
            plan.endpoint_id.clone(),
            plan.provider_id.clone(),
            plan.provider_api_format.clone(),
            None,
            None,
            true,
        )
        .expect("endpoint should build");
        endpoint.config = Some(json!({"response_header_rules": [
            {"action": "set", "key": "x-marker", "value": "ok"},
            {"action": "drop", "key": "x-private"},
            {"action": "set", "key": "content-type", "value": "application/problem+json"}
        ]}));
        let state = crate::AppState::new()
            .expect("state should build")
            .with_data_state_for_tests(
                aether_gateway_data::GatewayDataState::with_provider_catalog_repository_for_tests(
                    Arc::new(InMemoryProviderCatalogReadRepository::seed(
                        vec![],
                        vec![endpoint],
                        vec![],
                    )),
                ),
            );
        let mut payload = build_stream_failure_sync_payload(
            "trace-prefetch-rules",
            "openai_chat_sync_error".to_string(),
            None,
            BTreeMap::from([
                ("content-type".to_string(), "text/event-stream".to_string()),
                ("content-encoding".to_string(), "gzip".to_string()),
                ("x-private".to_string(), "provider-secret".to_string()),
            ]),
            None,
            b"",
            build_stream_failure_report("execution_runtime_stream_read_error", "failed", 502),
        );
        let provider_headers = payload.provider_headers.clone();

        super::prepare_stream_failure_client_headers(&state, &plan, &mut payload)
            .await
            .expect("client headers should prepare");

        let client_headers = payload.client_headers.as_ref().expect("client headers");
        assert_eq!(client_headers["x-marker"], "ok");
        assert_eq!(client_headers["content-type"], "application/problem+json");
        assert!(!client_headers.contains_key("x-private"));
        assert!(!client_headers.contains_key("content-encoding"));
        assert_eq!(payload.provider_headers, provider_headers);
    }

    #[test]
    fn committed_transport_failure_has_no_upstream_status() {
        for status_code in [502, 504] {
            let failure = build_stream_transport_failure_report(
                "execution_runtime_stream_read_error",
                "upstream disconnected",
                status_code,
            );

            assert_eq!(failure.status_code, status_code);
            assert_eq!(failure.upstream_status_code, None);
            assert!(failure.transport_error);
            assert!(!failure.honor_http_failover);
        }
    }

    #[test]
    fn precommit_protocol_error_is_transport_without_upstream_status() {
        let failure = build_stream_failure_from_execution_error(&ExecutionError {
            kind: ExecutionErrorKind::ProtocolError,
            phase: ExecutionPhase::StreamRead,
            message: "connection reset".to_string(),
            upstream_status: None,
            retryable: true,
            failover_recommended: true,
        });

        assert!(failure.transport_error);
        assert_eq!(failure.upstream_status_code, None);
        assert_eq!(failure.status_code, 502);
    }

    #[test]
    fn cancelled_stream_is_not_reclassified_as_transport_retry() {
        let failure = build_stream_failure_from_execution_error(&ExecutionError {
            kind: ExecutionErrorKind::Cancelled,
            phase: ExecutionPhase::StreamRead,
            message: "downstream cancelled".to_string(),
            upstream_status: None,
            retryable: true,
            failover_recommended: true,
        });

        assert!(!failure.transport_error);
    }

    #[test]
    fn execution_error_details_are_not_projected_to_stream_clients() {
        let secret = "Bearer stream-secret https://user:password@example.test/private";
        let failure = build_stream_failure_from_execution_error(&ExecutionError {
            kind: ExecutionErrorKind::ProtocolError,
            phase: ExecutionPhase::StreamRead,
            message: secret.to_string(),
            upstream_status: None,
            retryable: true,
            failover_recommended: true,
        });

        assert_eq!(failure.error_message, "Upstream response stream failed");
        let client_body = failure
            .to_json_string()
            .expect("stream failure should serialize");
        assert!(!client_body.contains(secret));
        assert!(!client_body.contains("stream-secret"));
    }

    #[test]
    fn upstream_execution_error_keeps_only_http_status_diagnostics() {
        let secret = "authorization=Bearer upstream-secret";
        let failure = build_stream_failure_from_execution_error(&ExecutionError {
            kind: ExecutionErrorKind::Upstream4xx,
            phase: ExecutionPhase::FirstByte,
            message: secret.to_string(),
            upstream_status: Some(429),
            retryable: true,
            failover_recommended: true,
        });

        assert_eq!(failure.error_message, "Upstream request returned HTTP 429");
        assert!(!failure
            .to_json_string()
            .expect("stream failure should serialize")
            .contains(secret));
    }

    #[test]
    fn internal_stream_failure_details_are_replaced_with_stable_text() {
        let secret = "failed near /Users/admin/.config with token=stream-secret";
        let failure =
            build_stream_failure_report("execution_runtime_stream_rewrite_error", secret, 502);

        assert_eq!(
            failure.error_message,
            "Execution runtime stream processing failed"
        );
        assert!(!failure
            .to_json_string()
            .expect("stream failure should serialize")
            .contains(secret));
    }

    #[test]
    fn midstream_failure_trace_uses_terminal_error_instead_of_buffered_sse() {
        let provider_buffered_body = concat!(
            "event: response.created\n",
            "data: {\"type\":\"response.created\",\"response\":{\"instructions\":\"AGENTS.md secret prompt\",\"tools\":[{\"name\":\"update_plan\"}]}}\n\n",
            "event: response.failed\n",
            "data: {\"type\":\"response.failed\",\"response\":{\"status\":\"failed\",\"error\":{\"type\":\"invalid_request\",\"message\":\"This content was flagged for possible cybersecurity risk.\",\"code\":\"cyber_policy_violation\",\"param\":\"input\",\"details\":{\"policy_category\":\"cybersecurity\",\"appeal_allowed\":true}}}}\n\n",
        )
        .as_bytes();
        let terminal_error = aether_ai_formats::api::extract_provider_private_stream_error_body(
            None,
            provider_buffered_body,
        )
        .expect("raw upstream SSE should expose its terminal provider error JSON");
        let failure = build_stream_failure_from_provider_error_body(400, &terminal_error);

        let payload = build_stream_failure_sync_payload(
            "trace-cyber-policy",
            "openai_responses_sync_error".to_string(),
            Some(json!({"request_id": "request-cyber-policy"})),
            BTreeMap::from([
                ("Content-Encoding".to_string(), "gzip".to_string()),
                ("Content-Length".to_string(), "4096".to_string()),
                ("Content-Type".to_string(), "text/event-stream".to_string()),
                (
                    REQUEST_ID_HEADER.to_string(),
                    "req_usage-cyber-risk-demo".to_string(),
                ),
            ]),
            None,
            provider_buffered_body,
            failure,
        );

        let trace_body = payload
            .report_context
            .as_ref()
            .and_then(|context| context.pointer("/upstream_response/body"))
            .expect("candidate trace should include the terminal error body");
        assert_eq!(
            trace_body,
            payload.body_json.as_ref().expect("usage error body")
        );
        assert_eq!(trace_body, &terminal_error);
        assert_eq!(trace_body["error"]["type"], json!("invalid_request"));
        assert_eq!(
            trace_body["error"]["message"],
            json!("This content was flagged for possible cybersecurity risk.")
        );
        assert_eq!(trace_body["error"]["code"], json!("cyber_policy_violation"));
        assert_eq!(trace_body["error"]["param"], json!("input"));
        assert_eq!(
            trace_body["error"]["details"],
            json!({
                "policy_category": "cybersecurity",
                "appeal_allowed": true
            })
        );
        assert_eq!(
            payload
                .report_context
                .as_ref()
                .and_then(|context| context.pointer("/upstream_response/headers/Content-Type")),
            Some(&json!("text/event-stream"))
        );
        assert_eq!(
            payload
                .report_context
                .as_ref()
                .and_then(|context| context.pointer("/upstream_response/headers/x-request-id")),
            Some(&json!("req_usage-cyber-risk-demo"))
        );
        assert_eq!(
            payload
                .report_context
                .as_ref()
                .and_then(|context| context.pointer("/provider_response_headers/Content-Type")),
            Some(&json!("text/event-stream"))
        );
        assert_eq!(
            payload
                .client_headers
                .as_ref()
                .and_then(|headers| headers.get("content-type"))
                .map(String::as_str),
            Some("application/json")
        );
        let trace_headers = payload
            .report_context
            .as_ref()
            .and_then(|context| context.pointer("/upstream_response/headers"))
            .and_then(serde_json::Value::as_object)
            .expect("candidate trace should include terminal JSON headers");
        assert_eq!(
            trace_headers
                .get("Content-Encoding")
                .and_then(|value| value.as_str()),
            Some("gzip")
        );
        assert_eq!(
            trace_headers
                .get("Content-Length")
                .and_then(|value| value.as_str()),
            Some("4096")
        );
        assert_eq!(
            payload
                .provider_headers
                .get("Content-Type")
                .map(String::as_str),
            Some("text/event-stream")
        );
        assert!(!payload
            .client_headers
            .as_ref()
            .expect("client headers")
            .keys()
            .any(|name| name.eq_ignore_ascii_case("content-encoding")));
        assert!(!payload
            .client_headers
            .as_ref()
            .expect("client headers")
            .keys()
            .any(|name| name.eq_ignore_ascii_case("content-length")));
        assert_eq!(
            payload
                .client_body_json
                .as_ref()
                .and_then(|body| body.pointer("/error/message")),
            Some(&json!(
                "This content was flagged for possible cybersecurity risk."
            ))
        );
        assert_eq!(
            payload
                .client_body_json
                .as_ref()
                .and_then(|body| body.pointer("/error/code")),
            Some(&json!(400))
        );
        assert_ne!(payload.client_body_json.as_ref(), Some(&terminal_error));
        assert!(!trace_body.to_string().contains("AGENTS.md secret prompt"));

        let raw_capture = payload
            .body_base64
            .as_deref()
            .and_then(|body| base64::engine::general_purpose::STANDARD.decode(body).ok())
            .expect("raw provider stream should remain available for usage auditing");
        assert_eq!(raw_capture, provider_buffered_body);
        assert!(String::from_utf8_lossy(&raw_capture).contains("AGENTS.md secret prompt"));
    }
}
