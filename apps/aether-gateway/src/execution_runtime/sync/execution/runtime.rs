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
#[cfg(any(test, feature = "testkit"))]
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

#[cfg(any(test, feature = "testkit"))]
type SyncOverrideFn = dyn Fn(&ExecutionPlan) -> Result<ExecutionResult, GatewayError> + Send + Sync;

#[cfg(any(test, feature = "testkit"))]
pub(crate) struct ClosureSyncExecutionRuntime(pub(crate) Arc<SyncOverrideFn>);

#[cfg(any(test, feature = "testkit"))]
impl std::fmt::Debug for ClosureSyncExecutionRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ClosureSyncExecutionRuntime")
    }
}

#[cfg(any(test, feature = "testkit"))]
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
#[derive(Debug)]
pub(crate) struct MockRouterSyncExecutionRuntime {
    pub(crate) base_url: String,
}

#[cfg(test)]
#[async_trait]
impl SyncExecutionRuntime for MockRouterSyncExecutionRuntime {
    async fn execute_candidate(
        &self,
        request: SyncCandidateRequest<'_>,
    ) -> Result<ExecutionResult, SyncExecutionFailure> {
        let failure = |message: String| SyncExecutionFailure {
            error_type: "execution_runtime_unavailable",
            message,
            status_code: None,
            latency_ms: None,
            fallback_kind: None,
        };
        let router = crate::test_support::wait_mock_router(&self.base_url)
            .await
            .ok_or_else(|| failure("mock execution runtime router not found".to_string()))?;
        let body = serde_json::to_vec(request.plan)
            .map_err(|error| failure(format!("mock plan serialize failed: {error}")))?;
        let http_request = axum::http::Request::builder()
            .method(axum::http::Method::POST)
            .uri("/v1/execute/sync")
            .header(axum::http::header::CONTENT_TYPE, "application/json")
            .header(crate::constants::TRACE_ID_HEADER, request.trace_id)
            .body(axum::body::Body::from(body))
            .map_err(|error| failure(format!("mock request build failed: {error}")))?;
        let response = tower::ServiceExt::oneshot(router, http_request)
            .await
            .map_err(|error| failure(format!("mock execution runtime failed: {error}")))?;
        if response.status() != axum::http::StatusCode::OK {
            return Err(failure(format!(
                "mock execution runtime returned HTTP {}",
                response.status()
            )));
        }
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .map_err(|error| failure(format!("mock response body failed: {error}")))?;
        serde_json::from_slice::<ExecutionResult>(&bytes)
            .map_err(|_| failure("mock execution runtime returned invalid JSON".to_string()))
    }
}
