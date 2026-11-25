//! Injected sync execution runtime.
//!
//! Production always uses [`DirectSyncCandidateRuntime`]; tests replace it with
//! a closure-backed fake through `with_execution_runtime_sync_override_for_tests`.
//! Keeping the seam on a trait rather than a `#[cfg(test)]` field means the
//! execution path is identical in both builds.

use std::sync::Arc;

use aether_contracts::{ExecutionPlan, ExecutionResult};
use aether_gateway_execution::stream::image_sync_progress::OpenAiImageSyncProgressSnapshot;
use async_trait::async_trait;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::AppState;
#[cfg(test)]
use crate::GatewayError;

#[derive(Debug)]
pub(crate) struct SyncExecutionFailure {
    pub(crate) error_type: &'static str,
    pub(crate) message: String,
    pub(crate) status_code: Option<u16>,
    pub(crate) latency_ms: Option<u64>,
    pub(crate) fallback_kind: Option<SyncExecutionFailureFallbackKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncExecutionFailureFallbackKind {
    UpstreamResponseTooLarge,
    UpstreamResponseDecode,
}

pub(crate) struct SyncCandidateRequest<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) plan: &'a ExecutionPlan,
    pub(crate) report_context: Option<&'a Value>,
    pub(crate) trace_id: &'a str,
    pub(crate) plan_kind: &'a str,
    pub(crate) candidate_started_unix_ms: u64,
    pub(crate) request_id_for_log: &'a str,
    pub(crate) candidate_id: Option<&'a str>,
    pub(crate) provider_name: &'a str,
    pub(crate) endpoint_id: &'a str,
    pub(crate) key_id: &'a str,
    pub(crate) model_name: &'a str,
    pub(crate) candidate_index: &'a str,
    pub(crate) progress_snapshot: Option<Arc<Mutex<OpenAiImageSyncProgressSnapshot>>>,
}

#[async_trait]
pub(crate) trait SyncExecutionRuntime: Send + Sync + std::fmt::Debug {
    async fn execute_candidate(
        &self,
        request: SyncCandidateRequest<'_>,
    ) -> Result<ExecutionResult, SyncExecutionFailure>;
}

pub(crate) struct DirectSyncCandidateRuntime;

impl std::fmt::Debug for DirectSyncCandidateRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DirectSyncCandidateRuntime")
    }
}

#[async_trait]
impl SyncExecutionRuntime for DirectSyncCandidateRuntime {
    async fn execute_candidate(
        &self,
        request: SyncCandidateRequest<'_>,
    ) -> Result<ExecutionResult, SyncExecutionFailure> {
        super::execute_direct_sync_runtime_candidate(
            request.state,
            request.plan,
            request.report_context,
            request.trace_id,
            request.plan_kind,
            request.candidate_started_unix_ms,
            request.request_id_for_log,
            request.candidate_id,
            request.provider_name,
            request.endpoint_id,
            request.key_id,
            request.model_name,
            request.candidate_index,
            request.progress_snapshot,
        )
        .await
    }
}

#[cfg(test)]
type SyncOverrideFn =
    dyn Fn(&ExecutionPlan) -> Result<ExecutionResult, GatewayError> + Send + Sync;

#[cfg(test)]
pub(crate) struct ClosureSyncExecutionRuntime(pub(crate) Arc<SyncOverrideFn>);

#[cfg(test)]
impl std::fmt::Debug for ClosureSyncExecutionRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ClosureSyncExecutionRuntime")
    }
}

/// Test-only bridge for the legacy base-url override: keeps the HTTP remote
/// runtime behind the same trait so the execution path stays trait-only while
/// the remaining base-url tests are migrated.
#[cfg(test)]
pub(crate) struct HttpSyncExecutionRuntime {
    pub(crate) base_url: String,
}

#[cfg(test)]
impl std::fmt::Debug for HttpSyncExecutionRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("HttpSyncExecutionRuntime")
    }
}

#[cfg(test)]
#[async_trait]
impl SyncExecutionRuntime for HttpSyncExecutionRuntime {
    async fn execute_candidate(
        &self,
        request: SyncCandidateRequest<'_>,
    ) -> Result<ExecutionResult, SyncExecutionFailure> {
        remote_http::execute_sync(
            request.state,
            &self.base_url,
            Some(request.trace_id),
            request.plan,
        )
        .await
        .map_err(|error| SyncExecutionFailure {
            error_type: "execution_runtime_unavailable",
            message: error.to_string(),
            status_code: None,
            latency_ms: None,
            fallback_kind: None,
        })
    }
}

#[cfg(test)]
#[async_trait]
impl SyncExecutionRuntime for ClosureSyncExecutionRuntime {
    async fn execute_candidate(
        &self,
        request: SyncCandidateRequest<'_>,
    ) -> Result<ExecutionResult, SyncExecutionFailure> {
        (self.0)(request.plan).map_err(|error| SyncExecutionFailure {
            error_type: "execution_runtime_unavailable",
            message: error.to_string(),
            status_code: None,
            latency_ms: None,
            fallback_kind: None,
        })
    }
}

#[cfg(test)]
mod remote_http {
    use aether_contracts::{ExecutionPlan, ExecutionResult};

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

    fn build_request(
        state: &AppState,
        base_url: &str,
        path: &str,
        trace_id: Option<&str>,
        plan: &ExecutionPlan,
    ) -> Result<reqwest::RequestBuilder, GatewayError> {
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
            .post(format!("{base_url}{path}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body);
        if let Some(trace_id) = trace_id.map(str::trim).filter(|value| !value.is_empty()) {
            request = request.header(TRACE_ID_HEADER, trace_id);
        }
        Ok(request)
    }

    pub(super) async fn execute_sync(
        state: &AppState,
        base_url: &str,
        trace_id: Option<&str>,
        plan: &ExecutionPlan,
    ) -> Result<ExecutionResult, GatewayError> {
        let response = build_request(state, base_url, "/v1/execute/sync", trace_id, plan)?
            .send()
            .await
            .map_err(|err| {
                GatewayError::Internal(format!(
                    "remote execution runtime request failed ({})",
                    remote_runtime_request_error_kind(&err)
                ))
            })?;
        if response.status() != http::StatusCode::OK {
            return Err(GatewayError::Internal(format!(
                "execution runtime returned HTTP {}",
                response.status()
            )));
        }
        let body = aether_http::read_response_bytes_with_limit(
            response,
            envelope_limit(aether_http::max_internal_buffered_body_bytes()),
        )
        .await
        .map_err(|err| {
            GatewayError::Internal(format!(
                "remote execution runtime response body failed ({})",
                match err {
                    aether_http::ResponseBodyReadError::TooLarge { .. } => "too_large",
                    aether_http::ResponseBodyReadError::Read(error) => {
                        remote_runtime_request_error_kind(&error)
                    }
                }
            ))
        })?;
        serde_json::from_slice::<ExecutionResult>(&body).map_err(|_| {
            GatewayError::Internal(
                "remote execution runtime returned invalid execution JSON".to_string(),
            )
        })
    }
}
