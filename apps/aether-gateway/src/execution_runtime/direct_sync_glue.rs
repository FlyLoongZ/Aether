//! App-side glue for the direct (in-process) upstream sync execution path.
//!
//! Driving one upstream HTTP call and decoding the response body lives in
//! `aether-gateway-upstream-transport`. What stays here is what needs `AppState`:
//!
//! * the sync execution entry points the gateway executes a plan with (`execute_sync_plan*`),
//!   including the test-only remote-runtime override and the OAuth success effect;
//! * manual-proxy traffic accounting (`record_manual_proxy_request_*`), which writes
//!   `ProxyNodeTrafficMutation` rows through `AppState`.
//!
//! `build_stream_summary_report_context` is pure and is called by the transport's
//! `DirectSyncExecutionRuntime::execute_stream`, so it lives there.

use aether_contracts::{
    ExecutionPlan, ExecutionResult, ProxySnapshot, PROXY_NODE_GENERATION_EXTRA_KEY,
};
use aether_data_contracts::repository::proxy_nodes::ProxyNodeTrafficMutation;
use aether_gateway_upstream_transport::{safe_transport_error_message, DirectSyncExecutionRuntime};
use serde_json::Value;

#[cfg(test)]
use crate::execution_runtime::remote_compat::execute_sync_plan_via_remote_execution_runtime;
use crate::{AppState, GatewayError};

pub(crate) async fn execute_sync_plan(
    state: &AppState,
    trace_id: Option<&str>,
    plan: &ExecutionPlan,
) -> Result<ExecutionResult, GatewayError> {
    execute_sync_plan_with_report_context(state, trace_id, plan, None).await
}

pub(crate) async fn execute_sync_plan_with_report_context(
    state: &AppState,
    trace_id: Option<&str>,
    plan: &ExecutionPlan,
    report_context: Option<&serde_json::Value>,
) -> Result<ExecutionResult, GatewayError> {
    crate::execution_runtime::transport_hooks::ensure_transport_hooks();

    #[cfg(test)]
    {
        let remote_execution_runtime_base_url = state
            .execution_runtime_override_base_url()
            .unwrap_or_default();
        if !remote_execution_runtime_base_url.trim().is_empty() {
            return execute_sync_plan_via_remote_execution_runtime(
                state,
                remote_execution_runtime_base_url,
                trace_id,
                plan,
            )
            .await;
        }
    }

    let _ = trace_id;
    let state_for_response_started = state.clone();
    match DirectSyncExecutionRuntime::new()
        .execute_sync_with_response_started(plan, move |event| {
            crate::orchestration::spawn_local_oauth_success_effect(
                state_for_response_started,
                plan,
                report_context,
                crate::orchestration::LocalOAuthSuccessEffect {
                    status_code: event.status_code,
                    request_started_at_unix_ms: Some(
                        event.response_observation.request_started_at_unix_ms,
                    ),
                    request_order_id: Some(&event.response_observation.request_order_id),
                },
            );
        })
        .await
    {
        Ok(result) => {
            record_manual_proxy_request_outcome(state, plan, result.status_code).await;
            Ok(result)
        }
        Err(err) => {
            record_manual_proxy_request_failure(state, plan).await;
            Err(GatewayError::Internal(safe_transport_error_message(&err)))
        }
    }
}

pub(crate) async fn record_manual_proxy_request_success(state: &AppState, plan: &ExecutionPlan) {
    record_manual_proxy_traffic(state, plan, 1, 0, 0, 0).await;
}

pub(crate) async fn record_manual_proxy_request_outcome(
    state: &AppState,
    plan: &ExecutionPlan,
    status_code: u16,
) {
    let failed_requests_delta = i64::from(status_code >= 400);
    record_manual_proxy_traffic(state, plan, 1, failed_requests_delta, 0, 0).await;
}

pub(crate) async fn record_manual_proxy_request_failure(state: &AppState, plan: &ExecutionPlan) {
    record_manual_proxy_traffic(state, plan, 1, 1, 0, 0).await;
}

pub(crate) async fn record_manual_proxy_stream_error(state: &AppState, plan: &ExecutionPlan) {
    record_manual_proxy_traffic(state, plan, 0, 0, 0, 1).await;
}

async fn record_manual_proxy_traffic(
    state: &AppState,
    plan: &ExecutionPlan,
    total_requests_delta: i64,
    failed_requests_delta: i64,
    dns_failures_delta: i64,
    stream_errors_delta: i64,
) {
    let Some((node_id, expected_node_generation)) = manual_proxy_node_binding(plan.proxy.as_ref())
    else {
        return;
    };
    let mutation = ProxyNodeTrafficMutation {
        node_id: node_id.clone(),
        expected_node_generation: Some(expected_node_generation),
        total_requests_delta,
        failed_requests_delta,
        dns_failures_delta,
        stream_errors_delta,
    };

    if let Err(error) = state.record_proxy_node_traffic(&mutation).await {
        tracing::warn!(
            node_id = %node_id,
            error = ?error,
            "failed to record manual proxy node traffic"
        );
    }
}

// Public so the app's transport test tree can reach it through the
// `execution_runtime::transport` forwarding module.
pub(crate) fn manual_proxy_node_binding(proxy: Option<&ProxySnapshot>) -> Option<(String, String)> {
    let proxy = proxy?;
    if proxy.enabled == Some(false) {
        return None;
    }
    let node_id = proxy
        .node_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)?;
    let expected_node_generation = proxy
        .extra
        .as_ref()
        .and_then(|extra| extra.get(PROXY_NODE_GENERATION_EXTRA_KEY))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)?;
    Some((node_id, expected_node_generation))
}
