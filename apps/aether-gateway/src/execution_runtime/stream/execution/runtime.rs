//! Test-only remote stream execution seam.
//!
//! Production always executes in-process. Tests that need a scripted remote
//! result install a scripted runtime through `with_mock_execution_runtime` or
//! `with_execution_runtime_stream_override_for_tests`; the in-process path
//! stays in `execute_execution_runtime_stream_inner`. A scripted closure that
//! returns `application/x-ndjson` frames is fed through the same client-facing
//! stream pipeline as `MockRouterStreamRemoteExecutionRuntime`; any other
//! scripted response is returned to the caller unchanged.

#[cfg(any(test, feature = "testkit"))]
use std::io::Error as IoError;
use std::time::Instant;

#[cfg(any(test, feature = "testkit"))]
use std::sync::Arc;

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

#[cfg(any(test, feature = "testkit"))]
use super::execute_stream_from_frame_stream_with_retry_scope;
#[cfg(test)]
use super::{maybe_build_stream_transport_error_stop_response, stream_elapsed_ms_since};
#[cfg(test)]
use crate::api::response::{attach_control_metadata_headers, build_client_response_from_parts};
use crate::provider_pool_demand::ProviderPoolInFlightGuard;
#[cfg(test)]
use crate::request_candidate_runtime::record_local_request_candidate_status;
use crate::{AppState, GatewayError};
#[cfg(any(test, feature = "testkit"))]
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

#[cfg(test)]
async fn post_stream_in_process(
    base_url: &str,
    trace_id: &str,
    plan: &ExecutionPlan,
) -> Result<axum::http::Response<axum::body::Body>, GatewayError> {
    let router = crate::tests::wait_mock_router(base_url)
        .await
        .ok_or_else(|| {
            GatewayError::Internal("mock execution runtime router not found".to_string())
        })?;
    let body = serde_json::to_vec(plan)
        .map_err(|error| GatewayError::Internal(format!("mock plan serialize failed: {error}")))?;
    let request = axum::http::Request::builder()
        .method(axum::http::Method::POST)
        .uri("/v1/execute/stream")
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .header(crate::constants::TRACE_ID_HEADER, trace_id)
        .body(axum::body::Body::from(body))
        .map_err(|error| GatewayError::Internal(format!("mock request build failed: {error}")))?;
    tower::ServiceExt::oneshot(router, request)
        .await
        .map_err(|error| GatewayError::Internal(format!("mock execution runtime failed: {error}")))
}

#[cfg(any(test, feature = "testkit"))]
#[derive(Debug)]
pub(crate) struct NoopStreamRemoteExecutionRuntime;

#[cfg(any(test, feature = "testkit"))]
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
pub(crate) struct MockRouterStreamRemoteExecutionRuntime {
    pub(crate) base_url: String,
}

#[cfg(any(test, feature = "testkit"))]
pub(crate) type StreamOverrideFn = dyn for<'a> Fn(StreamRemoteRequest<'a>) -> Option<Result<Option<Response<Body>>, GatewayError>>
    + Send
    + Sync;

#[cfg(any(test, feature = "testkit"))]
pub(crate) struct ClosureStreamExecutionRuntime(pub(crate) Arc<StreamOverrideFn>);

#[cfg(any(test, feature = "testkit"))]
impl ClosureStreamExecutionRuntime {
    pub(crate) fn new<F>(override_fn: F) -> Self
    where
        F: for<'a> Fn(
                StreamRemoteRequest<'a>,
            ) -> Option<Result<Option<Response<Body>>, GatewayError>>
            + Send
            + Sync
            + 'static,
    {
        Self(Arc::new(override_fn))
    }
}

#[cfg(any(test, feature = "testkit"))]
impl std::fmt::Debug for ClosureStreamExecutionRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ClosureStreamExecutionRuntime")
    }
}

#[cfg(any(test, feature = "testkit"))]
#[async_trait]
impl StreamRemoteExecutionRuntime for ClosureStreamExecutionRuntime {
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
            report_kind,
            report_context,
            candidate_started_unix_secs,
            stream_started_at,
            stage_trace,
            lifecycle_pending_recorded,
            provider_pool_in_flight_guard,
            mut retry_scope_out,
            mut retry_fallback_out,
        } = request;
        let scripted = (self.0)(StreamRemoteRequest {
            state,
            plan,
            trace_id,
            decision,
            plan_kind,
            plan_request_id_for_log,
            report_kind: &mut *report_kind,
            report_context: &mut *report_context,
            candidate_started_unix_secs,
            stream_started_at,
            stage_trace: &mut *stage_trace,
            lifecycle_pending_recorded: &mut *lifecycle_pending_recorded,
            provider_pool_in_flight_guard: &mut *provider_pool_in_flight_guard,
            retry_scope_out: retry_scope_out.as_deref_mut(),
            retry_fallback_out: retry_fallback_out.as_deref_mut(),
        })?;
        let response = match scripted {
            Ok(Some(response)) => response,
            Ok(None) => return Some(Ok(None)),
            Err(error) => return Some(Err(error)),
        };
        // Closures script either the old remote NDJSON frame response or a
        // final client response. Only the frame form needs the normal stream
        // pipeline (client SSE conversion, usage lifecycle, candidate status).
        if response.status() != http::StatusCode::OK || !is_ndjson_frame_response(&response) {
            return Some(Ok(Some(response)));
        }
        let frame_stream = response
            .into_body()
            .into_data_stream()
            .map_err(|error| IoError::other(error.to_string()))
            .boxed();
        Some(
            execute_stream_from_frame_stream_with_retry_scope(
                state,
                plan.clone(),
                trace_id,
                decision,
                plan_kind,
                report_kind.take(),
                report_context.take(),
                candidate_started_unix_secs,
                stream_started_at,
                stage_trace.clone(),
                *lifecycle_pending_recorded,
                frame_stream,
                false,
                provider_pool_in_flight_guard.take(),
                retry_scope_out,
                retry_fallback_out,
                None,
            )
            .await,
        )
    }
}

#[cfg(any(test, feature = "testkit"))]
fn is_ndjson_frame_response(response: &Response<Body>) -> bool {
    response
        .headers()
        .get(http::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.split(';').next().is_some_and(|media_type| {
                media_type
                    .trim()
                    .eq_ignore_ascii_case("application/x-ndjson")
            })
        })
}

#[cfg(test)]
#[async_trait]
impl StreamRemoteExecutionRuntime for MockRouterStreamRemoteExecutionRuntime {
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
                let response =
                    match post_stream_in_process(remote_execution_runtime_base_url, trace_id, plan)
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
                                    finished_at: Some(request_candidate_instant(
                                        terminal_unix_secs,
                                    )),
                                },
                            )
                            .await;
                            if let Some(response) =
                                maybe_build_stream_transport_error_stop_response(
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
                    let status = response.status().as_u16();
                    let headers: std::collections::BTreeMap<String, String> = response
                        .headers()
                        .iter()
                        .filter_map(|(name, value)| {
                            value
                                .to_str()
                                .ok()
                                .map(|value| (name.as_str().to_string(), value.to_string()))
                        })
                        .collect();
                    let body = response.into_body();
                    return Ok(Some(attach_control_metadata_headers(
                        build_client_response_from_parts(
                            status,
                            &headers,
                            body,
                            trace_id,
                            Some(decision),
                        )?,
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
                    .into_body()
                    .into_data_stream()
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
