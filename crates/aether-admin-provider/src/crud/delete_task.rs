//! `DELETE /api/admin/providers/{id}` and `GET …/delete-task/{task_id}`.
//!
//! `DELETE` queues a background task (the app owns the queue) and answers with
//! the task id; the `GET` returns the task's terminal state and tags completed /
//! failed reads with their own audit events.
//!
//! # The task type is a mirror
//!
//! The app's `LocalProviderDeleteTaskState` lives in `state/types.rs` and is
//! written by the background task runtime as well as by this family, so it did
//! not move. [`AdminProviderDeleteTask`](crate::host::AdminProviderDeleteTask) is
//! the field-for-field mirror the host hands over, and
//! [`build_admin_provider_delete_task_payload`](crate::shared::support::build_admin_provider_delete_task_payload)
//! renders it. The `status` string is carried verbatim because both the payload
//! and the audit decision key off it.

use crate::host::ProviderHost;
use crate::shared::paths::{admin_provider_delete_task_parts, admin_provider_id_for_manage_path};
use crate::shared::support::build_admin_provider_delete_task_payload;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

fn build_admin_provider_not_found_response(detail: impl Into<String>) -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": detail.into() })),
    )
        .into_response()
}

/// Tag a terminal-state read with its audit event.
///
/// `running` and `pending` reads are not audited: an operator polling a delete
/// would otherwise write one audit row per poll.
fn build_admin_provider_delete_task_terminal_audit<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    task_id: &str,
    task_status: &str,
    response: Response<Body>,
) -> Response<Body> {
    match task_status {
        "completed" => state.attach_admin_audit_response(
            response,
            "admin_provider_delete_task_completed_viewed",
            "view_provider_delete_task_terminal_state",
            "provider_delete_task",
            &format!("{provider_id}:{task_id}"),
        ),
        "failed" => state.attach_admin_audit_response(
            response,
            "admin_provider_delete_task_failed_viewed",
            "view_provider_delete_task_terminal_state",
            "provider_delete_task",
            &format!("{provider_id}:{task_id}"),
        ),
        _ => response,
    }
}

pub async fn maybe_build_local_admin_provider_delete_task_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    route_kind: Option<&str>,
) -> Result<Option<Response<Body>>, ContractError> {
    if route_kind == Some("delete_provider") && request_context.method() == http::Method::DELETE {
        let Some(provider_id) = admin_provider_id_for_manage_path(request_context.path()) else {
            return Ok(Some(build_admin_provider_not_found_response(
                "Provider 不存在",
            )));
        };
        let Some(task_id) = state
            .submit_provider_delete_task(&provider_id, Some("admin"))
            .await?
        else {
            return Ok(Some(build_admin_provider_not_found_response(
                "提供商不存在",
            )));
        };
        return Ok(Some(
            state.attach_admin_audit_response(
                Json(json!({
                    "task_id": task_id,
                    "run_id": task_id,
                    "status": "pending",
                    "message": "删除任务已提交，提供商已进入后台删除队列",
                }))
                .into_response(),
                "admin_provider_delete_queued",
                "delete_provider",
                "provider",
                &provider_id,
            ),
        ));
    }

    if route_kind == Some("delete_provider_task") && request_context.method() == http::Method::GET {
        let Some((provider_id, task_id)) = admin_provider_delete_task_parts(request_context.path())
        else {
            return Ok(Some(build_admin_provider_not_found_response(
                "Task not found",
            )));
        };
        let Some(task) = state.get_provider_delete_task(&task_id) else {
            return Ok(Some(build_admin_provider_not_found_response(
                "Task not found",
            )));
        };
        if task.provider_id != provider_id {
            return Ok(Some(build_admin_provider_not_found_response(
                "Task not found",
            )));
        }
        return Ok(Some(build_admin_provider_delete_task_terminal_audit(
            state,
            &provider_id,
            &task_id,
            task.status.as_str(),
            Json(build_admin_provider_delete_task_payload(&task)).into_response(),
        )));
    }

    Ok(None)
}
