//! Remote stream execution seam.
//!
//! Production installs `NoopStreamRemoteExecutionRuntime`; tests that need a
//! remote execution runtime install `HttpStreamRemoteExecutionRuntime` via
//! `with_execution_runtime_override_base_url`. The in-process path stays in
//! `execute_execution_runtime_stream_inner`.

#[cfg(test)]
use std::io::Error as IoError;
use std::time::Instant;

#[cfg(test)]
use aether_contracts::unix_time::current_unix_ms as current_request_candidate_unix_ms;
use aether_contracts::ExecutionPlan;
#[cfg(test)]
use aether_contracts::ExecutionResponseObservation;
#[cfg(test)]
use aether_data_contracts::repository::candidates::RequestCandidateStatus;
use aether_gateway_control::GatewayControlDecision;
use aether_runtime_state::stage_metrics::RequestStageTrace;
#[cfg(test)]
use aether_scheduler_core::{request_candidate_instant, SchedulerRequestCandidateStatusUpdate};
use async_trait::async_trait;
use axum::body::Body;
use axum::http::Response;
use serde_json::Value;

#[cfg(test)]
use super::{
    execute_stream_from_frame_stream_with_retry_scope,
    maybe_build_stream_transport_error_stop_response, stream_elapsed_ms_since,
};
#[cfg(test)]
use crate::api::response::{attach_control_metadata_headers, build_client_response};
use crate::provider_pool_demand::ProviderPoolInFlightGuard;
#[cfg(test)]
use crate::request_candidate_runtime::record_local_request_candidate_status;
use crate::{AppState, GatewayError};
#[cfg(test)]
use futures_util::{StreamExt, TryStreamExt};
#[cfg(test)]
use tracing::warn;

#[allow(dead_code)] // fields are read by the test-only Http implementation
pub(crate) struct StreamRemoteRequest<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) plan: &'a ExecutionPlan,
    pub(crate) trace_id: &'a str,
    pub(crate) decision: &'a GatewayControlDecision,
    pub(crate) plan_kind: &'a str,
    pub(crate) plan_request_id_for_log: &'a str,
    pub(crate) report_kind: &'a mut Option<String>,
    pub(crate) report_context: &'a mut Option<Value>,
    pub(crate) candidate_started_unix_secs: u64,
    pub(crate) stream_started_at: Instant,
    pub(crate) stage_trace: &'a mut RequestStageTrace,
    pub(crate) lifecycle_pending_recorded: &'a mut bool,
    pub(crate) provider_pool_in_flight_guard: &'a mut Option<ProviderPoolInFlightGuard>,
    pub(crate) retry_scope_out: Option<&'a mut aether_ai_serving::AiAttemptRetryScope>,
    pub(crate) retry_fallback_out: Option<&'a mut Option<Response<Body>>>,
}

#[async_trait]
pub(crate) trait StreamRemoteExecutionRuntime: Send + Sync + std::fmt::Debug {
    async fn execute_remote(
        &self,
        request: StreamRemoteRequest<'_>,
    ) -> Option<Result<Option<Response<Body>>, GatewayError>>;
}

#[derive(Debug)]
pub(crate) struct NoopStreamRemoteExecutionRuntime;

#[async_trait]
impl StreamRemoteExecutionRuntime for NoopStreamRemoteExecutionRuntime {
    async fn execute_remote(
        &self,
        _request: StreamRemoteRequest<'_>,
    ) -> Option<Result<Option<Response<Body>>, GatewayError>> {
        None
    }
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) struct HttpStreamRemoteExecutionRuntime {
    pub(crate) base_url: String,
}

#[cfg(test)]
#[async_trait]
impl StreamRemoteExecutionRuntime for HttpStreamRemoteExecutionRuntime {
    async fn execute_remote(
        &self,
        request: StreamRemoteRequest<'_>,
    ) -> Option<Result<Option<Response<Body>>, GatewayError>> {
        let StreamRemoteRequest {
            state,
            plan,
            trace_id,
            decision,
            plan_kind,
            plan_request_id_for_log,
            report_kind: report_kind_ref,
            report_context: report_context_ref,
            candidate_started_unix_secs,
            stream_started_at,
            stage_trace,
            lifecycle_pending_recorded,
            provider_pool_in_flight_guard,
            retry_scope_out,
            retry_fallback_out,
        } = request;
        let remote_execution_runtime_base_url = self.base_url.as_str();
        Some(
            async move {
                let remote_request_started_at_unix_ms = current_request_candidate_unix_ms();
                let remote_request_order_id = uuid::Uuid::now_v7().to_string();
                let response = match remote_http::post_stream(
                    state,
                    remote_execution_runtime_base_url,
                    Some(trace_id),
                    plan,
                )
                .await
                {
                    Ok(response) => response,
                    Err(_err) => {
                        let transport_error_message =
                            "Remote execution runtime unavailable".to_string();
                        warn!(
                            event_name = "stream_execution_runtime_remote_unavailable",
                            log_type = "ops",
                            trace_id = %trace_id,
                            request_id = %plan_request_id_for_log,
                            candidate_id = ?plan.candidate_id,
                            error_category = "execution_runtime_unavailable",
                            "gateway remote execution runtime stream unavailable"
                        );
                        let terminal_unix_secs = current_request_candidate_unix_ms();
                        record_local_request_candidate_status(
                            state,
                            plan,
                            report_context_ref.as_ref(),
                            SchedulerRequestCandidateStatusUpdate {
                                status: RequestCandidateStatus::Failed,
                                status_code: None,
                                error_type: Some("execution_runtime_unavailable".to_string()),
                                error_message: Some(transport_error_message.clone()),
                                latency_ms: Some(stream_elapsed_ms_since(stream_started_at)),
                                started_at: Some(request_candidate_instant(
                                    candidate_started_unix_secs,
                                )),
                                finished_at: Some(request_candidate_instant(terminal_unix_secs)),
                            },
                        )
                        .await;
                        if let Some(response) = maybe_build_stream_transport_error_stop_response(
                            state,
                            plan,
                            report_context_ref.as_ref(),
                            trace_id,
                            decision,
                            "execution_runtime_unavailable",
                            transport_error_message.as_str(),
                            stream_elapsed_ms_since(stream_started_at),
                        )
                        .await?
                        {
                            return Ok(Some(response));
                        }
                        return Ok(None);
                    }
                };

                if response.status() != http::StatusCode::OK {
                    let terminal_unix_secs = current_request_candidate_unix_ms();
                    record_local_request_candidate_status(
                        state,
                        plan,
                        report_context_ref.as_ref(),
                        SchedulerRequestCandidateStatusUpdate {
                            status: RequestCandidateStatus::Failed,
                            status_code: Some(response.status().as_u16()),
                            error_type: Some("execution_runtime_http_error".to_string()),
                            error_message: Some(format!(
                                "execution runtime returned HTTP {}",
                                response.status()
                            )),
                            latency_ms: None,
                            started_at: Some(request_candidate_instant(
                                candidate_started_unix_secs,
                            )),
                            finished_at: Some(request_candidate_instant(terminal_unix_secs)),
                        },
                    )
                    .await;
                    return Ok(Some(attach_control_metadata_headers(
                        build_client_response(response, trace_id, Some(decision))?,
                        Some(plan.request_id.as_str()),
                        plan.candidate_id.as_deref(),
                    )?));
                }

                let remote_response_observed_at_unix_ms = current_request_candidate_unix_ms();
                let remote_fallback_observation = ExecutionResponseObservation {
                    request_started_at_unix_ms: remote_request_started_at_unix_ms,
                    response_headers_observed_at_unix_ms: remote_response_observed_at_unix_ms,
                    request_order_id: remote_request_order_id,
                };
                let frame_stream = response
                    .bytes_stream()
                    .map_err(|err| IoError::other(err.to_string()))
                    .boxed();
                return execute_stream_from_frame_stream_with_retry_scope(
                    state,
                    plan.clone(),
                    trace_id,
                    decision,
                    plan_kind,
                    report_kind_ref.take(),
                    report_context_ref.take(),
                    candidate_started_unix_secs,
                    stream_started_at,
                    stage_trace.clone(),
                    *lifecycle_pending_recorded,
                    frame_stream,
                    false,
                    provider_pool_in_flight_guard.take(),
                    retry_scope_out,
                    retry_fallback_out,
                    Some(remote_fallback_observation),
                )
                .await;
            }
            .await,
        )
    }
}

#[cfg(test)]
mod remote_http {
    use aether_contracts::ExecutionPlan;

    use crate::constants::TRACE_ID_HEADER;
    use crate::{AppState, GatewayError};

    fn envelope_limit(decoded_body_limit: usize) -> usize {
        aether_gateway_upstream_transport::transport::maximum_base64_len_for_decoded_limit(
            decoded_body_limit,
        )
        .saturating_add(decoded_body_limit)
        .saturating_add(8 * 1024 * 1024)
        .min(256 * 1024 * 1024)
    }

    fn remote_runtime_request_error_kind(error: &reqwest::Error) -> &'static str {
        if error.is_timeout() {
            "timeout"
        } else if error.is_connect() {
            "connect"
        } else if error.is_request() {
            "request"
        } else if error.is_body() {
            "body"
        } else if error.is_decode() {
            "decode"
        } else {
            "transport"
        }
    }

    pub(super) async fn post_stream(
        state: &AppState,
        base_url: &str,
        trace_id: Option<&str>,
        plan: &ExecutionPlan,
    ) -> Result<reqwest::Response, GatewayError> {
        let envelope_limit = envelope_limit(aether_http::max_internal_buffered_body_bytes());
        let body = aether_gateway_upstream_transport::transport::serialize_serializable_with_limit(
            plan,
            envelope_limit,
        )
        .map_err(|error| {
            let kind = match error {
                aether_gateway_upstream_transport::transport::ExecutionRuntimeTransportError::BodyTooLarge {
                    ..
                } => "too_large",
                _ => "encode",
            };
            GatewayError::Internal(format!(
                "remote execution runtime request body failed ({kind})"
            ))
        })?;
        let mut request = state
            .client
            .post(format!("{base_url}/v1/execute/stream"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body);
        if let Some(trace_id) = trace_id.map(str::trim).filter(|value| !value.is_empty()) {
            request = request.header(TRACE_ID_HEADER, trace_id);
        }
        request.send().await.map_err(|err| {
            GatewayError::Internal(format!(
                "remote execution runtime request failed ({})",
                remote_runtime_request_error_kind(&err)
            ))
        })
    }
}
