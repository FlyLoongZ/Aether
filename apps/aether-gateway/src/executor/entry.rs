//! Executor entry points.
//!
//! These are what `handlers::proxy` calls: they decide whether a control
//! decision names a local execution at all, then hand it to one of the two
//! decision paths. They lived in `orchestration`, which made `orchestration`
//! name `stream_path` and `sync_path` while those two named `orchestration` back
//! for the six `maybe_execute_*_via_local_*` builders and
//! `parse_local_request_body`. At the crate root the arrow only goes one way.

use std::future::Future;
use std::pin::Pin;

use crate::control::GatewayControlDecision;
use crate::{AppState, GatewayError};

use super::outcome::LocalExecutionRequestOutcome;
use super::stream_path::maybe_execute_via_stream_decision_path;
use super::sync_path::maybe_execute_via_sync_decision_path;

pub(crate) fn maybe_execute_sync_request<'a>(
    state: &'a AppState,
    parts: &'a axum::http::request::Parts,
    body_bytes: &'a axum::body::Bytes,
    trace_id: &'a str,
    decision: Option<&'a GatewayControlDecision>,
) -> Pin<Box<dyn Future<Output = Result<LocalExecutionRequestOutcome, GatewayError>> + Send + 'a>> {
    Box::pin(async move {
        let Some(decision) = decision else {
            return Ok(LocalExecutionRequestOutcome::NoPath);
        };
        #[cfg(not(any(test, feature = "testkit")))]
        {
            if parts.method != http::Method::POST {
                return Ok(LocalExecutionRequestOutcome::NoPath);
            }
            return maybe_execute_via_sync_decision_path(
                state, parts, body_bytes, trace_id, decision,
            )
            .await;
        }
        #[cfg(any(test, feature = "testkit"))]
        {
            if state
                .execution_runtime_override_base_url()
                .unwrap_or_default()
                .is_empty()
                && parts.method != http::Method::POST
            {
                return Ok(LocalExecutionRequestOutcome::NoPath);
            }
            maybe_execute_via_sync_decision_path(state, parts, body_bytes, trace_id, decision).await
        }
    })
}

pub(crate) fn maybe_execute_stream_request<'a>(
    state: &'a AppState,
    parts: &'a axum::http::request::Parts,
    body_bytes: &'a axum::body::Bytes,
    trace_id: &'a str,
    decision: Option<&'a GatewayControlDecision>,
) -> Pin<Box<dyn Future<Output = Result<LocalExecutionRequestOutcome, GatewayError>> + Send + 'a>> {
    Box::pin(async move {
        let Some(decision) = decision else {
            return Ok(LocalExecutionRequestOutcome::NoPath);
        };
        #[cfg(not(any(test, feature = "testkit")))]
        {
            if parts.method != http::Method::POST {
                return Ok(LocalExecutionRequestOutcome::NoPath);
            }
            return maybe_execute_via_stream_decision_path(
                state, parts, body_bytes, trace_id, decision,
            )
            .await;
        }
        #[cfg(any(test, feature = "testkit"))]
        {
            if state
                .execution_runtime_override_base_url()
                .unwrap_or_default()
                .is_empty()
                && parts.method != http::Method::POST
            {
                return Ok(LocalExecutionRequestOutcome::NoPath);
            }
            maybe_execute_via_stream_decision_path(state, parts, body_bytes, trace_id, decision)
                .await
        }
    })
}
