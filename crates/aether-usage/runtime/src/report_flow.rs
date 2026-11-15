//! The execution-report hand-off flow.
//!
//! A report arriving from the execution runtime is either handled locally —
//! the gateway recorded the request candidate itself, so it can write the
//! terminal status and apply the local effects without a round trip — or
//! dropped when no actionable context can be resolved. Everything the flow
//! needs from the host application arrives through [`crate::report_ports`], so
//! this module holds no application state.

use aether_contracts::{ContractError, ExecutionError};
use aether_data_contracts::repository::candidates::RequestCandidateStatus;
use aether_scheduler_core::{
    execution_error_details, request_candidate_instant, SchedulerRequestCandidateStatusUpdate,
};
use tracing::{debug, warn};

use crate::event::now_ms;
use crate::report::{
    is_local_ai_stream_report_kind, is_local_ai_sync_report_kind, report_request_id,
    should_handle_local_stream_report, should_handle_local_sync_report,
    stream_report_missing_terminal_event, stream_report_represents_failure,
    sync_report_represents_failure, GatewayStreamReportRequest, GatewaySyncReportRequest,
    STREAM_MISSING_TERMINAL_EVENT_CATEGORY, STREAM_MISSING_TERMINAL_EVENT_MESSAGE,
    STREAM_TERMINAL_ERROR_CATEGORY, STREAM_TERMINAL_ERROR_MESSAGE,
};
use crate::report_context_glue::resolve_locally_actionable_report_context;
use crate::report_ports::{
    LocalReportEffect, LocalReportEffectSink, ReportContextResolver, ReportTaskSpawner,
    RequestCandidateStatusSink, TASK_KEY_USAGE_SYNC_REPORT,
};

fn log_local_report_handled(
    trace_id: &str,
    report_kind: &str,
    report_scope: &'static str,
    report_context: Option<&serde_json::Value>,
) {
    debug!(
        event_name = "execution_report_handled_locally",
        log_type = "debug",
        debug_context = "redacted",
        trace_id = %trace_id,
        report_scope,
        report_kind = %report_kind,
        report_request_id = %short_report_request_id(report_request_id(report_context)),
        has_report_context = report_context.is_some(),
        "gateway handled execution report locally"
    );
}

fn log_local_report_effect_only(
    trace_id: &str,
    report_kind: &str,
    report_scope: &'static str,
    report_context: Option<&serde_json::Value>,
) {
    debug!(
        event_name = "execution_report_effect_handled_locally",
        log_type = "debug",
        debug_context = "redacted",
        trace_id = %trace_id,
        report_scope,
        report_kind = %report_kind,
        report_request_id = %short_report_request_id(report_request_id(report_context)),
        has_report_context = report_context.is_some(),
        "gateway handled execution report locally without actionable request-candidate context"
    );
}

fn log_dropped_report(
    trace_id: &str,
    report_kind: &str,
    report_scope: &'static str,
    report_context: Option<&serde_json::Value>,
) {
    warn!(
        event_name = "execution_report_dropped",
        log_type = "ops",
        status = "dropped",
        trace_id = %trace_id,
        report_scope,
        report_kind = %report_kind,
        report_request_id = %short_report_request_id(report_request_id(report_context)),
        has_report_context = report_context.is_some(),
        "gateway dropped execution report because local handling context was not actionable"
    );
}

/// Compact form of a request id for log lines.
///
/// Mirrors `aether_gateway_frontdoor::short_request_id`. Duplicated instead of
/// depended on: the front door is the HTTP edge (axum middleware, body
/// buffering) and this crate must not pull it in for a log-formatting helper.
fn short_report_request_id(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return "-".to_string();
    }

    if trimmed.chars().count() <= 12 {
        return trimmed.to_string();
    }

    if looks_like_uuid(trimmed) {
        return trimmed.chars().take(8).collect();
    }

    let prefix: String = trimmed.chars().take(6).collect();
    let suffix: String = trimmed
        .chars()
        .rev()
        .take(4)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("{prefix}...{suffix}")
}

fn looks_like_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }

    for (index, byte) in bytes.iter().enumerate() {
        let is_hyphen = matches!(index, 8 | 13 | 18 | 23);
        if is_hyphen {
            if *byte != b'-' {
                return false;
            }
            continue;
        }

        if !byte.is_ascii_hexdigit() {
            return false;
        }
    }

    true
}

pub async fn submit_sync_report(
    host: &(impl ReportContextResolver + RequestCandidateStatusSink + LocalReportEffectSink + ?Sized),
    mut payload: GatewaySyncReportRequest,
) -> Result<(), ContractError> {
    let original_report_context = payload.report_context.take();
    if let Some(report_context) =
        resolve_locally_actionable_report_context(host, original_report_context.as_ref()).await
    {
        payload.report_context = Some(report_context);
        if should_handle_local_sync_report(
            payload.report_context.as_ref(),
            payload.report_kind.as_str(),
        ) {
            handle_local_sync_report(host, &payload).await?;
            log_local_report_handled(
                payload.trace_id.as_str(),
                &payload.report_kind,
                "sync",
                payload.report_context.as_ref(),
            );
            return Ok(());
        }
    }
    payload.report_context = original_report_context;

    if should_handle_local_sync_report(
        payload.report_context.as_ref(),
        payload.report_kind.as_str(),
    ) {
        handle_local_sync_report(host, &payload).await?;
        log_local_report_handled(
            payload.trace_id.as_str(),
            &payload.report_kind,
            "sync",
            payload.report_context.as_ref(),
        );
        return Ok(());
    }

    if payload.report_context.is_some()
        && is_local_ai_sync_report_kind(payload.report_kind.as_str())
    {
        handle_local_sync_report(host, &payload).await?;
        log_local_report_effect_only(
            payload.trace_id.as_str(),
            &payload.report_kind,
            "sync",
            payload.report_context.as_ref(),
        );
        return Ok(());
    }

    log_dropped_report(
        payload.trace_id.as_str(),
        &payload.report_kind,
        "sync",
        payload.report_context.as_ref(),
    );
    Ok(())
}

/// Spawn `submit_sync_report` on the host's task runtime.
///
/// The host is cloned into the task: the report must outlive the request that
/// produced it.
pub fn spawn_sync_report<H>(host: H, payload: GatewaySyncReportRequest)
where
    H: ReportContextResolver
        + RequestCandidateStatusSink
        + LocalReportEffectSink
        + ReportTaskSpawner
        + Clone
        + Send
        + Sync
        + 'static,
{
    let report_request_id_for_log =
        short_report_request_id(report_request_id(payload.report_context.as_ref()));
    let task_host = host.clone();
    host.spawn_report_task(
        TASK_KEY_USAGE_SYNC_REPORT,
        Box::pin(async move {
            let trace_id = payload.trace_id.clone();
            if let Err(err) = submit_sync_report(&task_host, payload).await {
                warn!(
                    event_name = "execution_report_submit_failed",
                    log_type = "ops",
                    trace_id = %trace_id,
                    report_scope = "sync",
                    report_request_id = %report_request_id_for_log,
                    error = ?err,
                    "gateway failed to submit sync execution report"
                );
            }
        }),
    );
}

pub async fn submit_stream_report(
    host: &(impl ReportContextResolver + RequestCandidateStatusSink + LocalReportEffectSink + ?Sized),
    mut payload: GatewayStreamReportRequest,
) -> Result<(), ContractError> {
    let original_report_context = payload.report_context.take();
    if let Some(report_context) =
        resolve_locally_actionable_report_context(host, original_report_context.as_ref()).await
    {
        payload.report_context = Some(report_context);
        if should_handle_local_stream_report(
            payload.report_context.as_ref(),
            payload.report_kind.as_str(),
        ) {
            handle_local_stream_report(host, &payload).await?;
            log_local_report_handled(
                payload.trace_id.as_str(),
                &payload.report_kind,
                "stream",
                payload.report_context.as_ref(),
            );
            return Ok(());
        }
    }
    payload.report_context = original_report_context;

    if should_handle_local_stream_report(
        payload.report_context.as_ref(),
        payload.report_kind.as_str(),
    ) {
        handle_local_stream_report(host, &payload).await?;
        log_local_report_handled(
            payload.trace_id.as_str(),
            &payload.report_kind,
            "stream",
            payload.report_context.as_ref(),
        );
        return Ok(());
    }

    if payload.report_context.is_some()
        && is_local_ai_stream_report_kind(payload.report_kind.as_str())
    {
        handle_local_stream_report(host, &payload).await?;
        log_local_report_effect_only(
            payload.trace_id.as_str(),
            &payload.report_kind,
            "stream",
            payload.report_context.as_ref(),
        );
        return Ok(());
    }

    log_dropped_report(
        payload.trace_id.as_str(),
        &payload.report_kind,
        "stream",
        payload.report_context.as_ref(),
    );
    Ok(())
}

async fn handle_local_sync_report(
    host: &(impl RequestCandidateStatusSink + LocalReportEffectSink + ?Sized),
    payload: &GatewaySyncReportRequest,
) -> Result<(), ContractError> {
    let terminal_unix_ms = now_ms();
    let (error_type, error_message) =
        execution_error_details(None::<&ExecutionError>, payload.body_json.as_ref());
    let status = if sync_report_represents_failure(payload, error_type.as_deref()) {
        RequestCandidateStatus::Failed
    } else {
        RequestCandidateStatus::Success
    };
    let latency_ms = payload
        .telemetry
        .as_ref()
        .and_then(|telemetry| telemetry.elapsed_ms);
    host.record_report_request_candidate_status(
        payload.report_context.as_ref(),
        SchedulerRequestCandidateStatusUpdate {
            status,
            status_code: Some(payload.status_code),
            error_type,
            error_message,
            latency_ms,
            started_at: None,
            finished_at: Some(request_candidate_instant(terminal_unix_ms)),
        },
    )
    .await?;
    host.apply_local_report_effect(LocalReportEffect::Sync { payload })
        .await
}

async fn handle_local_stream_report(
    host: &(impl RequestCandidateStatusSink + LocalReportEffectSink + ?Sized),
    payload: &GatewayStreamReportRequest,
) -> Result<(), ContractError> {
    let terminal_unix_ms = now_ms();
    let latency_ms = payload
        .telemetry
        .as_ref()
        .and_then(|telemetry| telemetry.elapsed_ms);
    let failed = stream_report_represents_failure(payload);
    let missing_terminal_event = stream_report_missing_terminal_event(payload);
    host.record_report_request_candidate_status(
        payload.report_context.as_ref(),
        SchedulerRequestCandidateStatusUpdate {
            status: if failed {
                RequestCandidateStatus::Failed
            } else {
                RequestCandidateStatus::Success
            },
            status_code: Some(payload.status_code),
            error_type: failed.then(|| {
                if payload.status_code >= 400 {
                    "stream_http_error".to_string()
                } else if missing_terminal_event {
                    STREAM_MISSING_TERMINAL_EVENT_CATEGORY.to_string()
                } else {
                    STREAM_TERMINAL_ERROR_CATEGORY.to_string()
                }
            }),
            error_message: failed.then(|| {
                payload
                    .terminal_summary
                    .as_ref()
                    .and_then(|summary| summary.parser_error.clone())
                    .unwrap_or_else(|| {
                        if missing_terminal_event {
                            STREAM_MISSING_TERMINAL_EVENT_MESSAGE.to_string()
                        } else {
                            STREAM_TERMINAL_ERROR_MESSAGE.to_string()
                        }
                    })
            }),
            latency_ms,
            started_at: None,
            finished_at: Some(request_candidate_instant(terminal_unix_ms)),
        },
    )
    .await?;
    host.apply_local_report_effect(LocalReportEffect::Stream { payload })
        .await
}
