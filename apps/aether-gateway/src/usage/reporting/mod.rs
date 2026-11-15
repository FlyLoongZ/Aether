//! Execution-report glue: application adapter for the report flow.
//!
//! The flow itself (resolve context, record the request-candidate status, apply
//! local effects, or drop the report) lives in
//! `aether_usage_runtime::report_flow`. This module keeps the app-side pieces:
//!
//! - [`ports`] implements the runtime's report ports for `AppState`,
//! - [`context`] keeps the `AppState`-shaped wallet-fallback wrapper,
//! - the entry points below re-export the runtime flow under their old names
//!   and convert the boundary error once, from `ContractError` to
//!   `GatewayError`.
//!
//! [`failure`] stays here: it classifies the app's own `GatewayError`.

pub(crate) use aether_usage_runtime::{GatewayStreamReportRequest, GatewaySyncReportRequest};

use crate::{AppState, GatewayError};

mod context;
pub(crate) mod failure;
mod ports;

pub(crate) use context::attach_plan_wallet_fallback_context;

pub(crate) async fn submit_sync_report(
    state: &AppState,
    payload: GatewaySyncReportRequest,
) -> Result<(), GatewayError> {
    aether_usage_runtime::submit_sync_report(state, payload)
        .await
        .map_err(GatewayError::from)
}

pub(crate) fn spawn_sync_report(state: AppState, payload: GatewaySyncReportRequest) {
    aether_usage_runtime::spawn_sync_report(state, payload);
}

pub(crate) async fn submit_stream_report(
    state: &AppState,
    payload: GatewayStreamReportRequest,
) -> Result<(), GatewayError> {
    aether_usage_runtime::submit_stream_report(state, payload)
        .await
        .map_err(GatewayError::from)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
