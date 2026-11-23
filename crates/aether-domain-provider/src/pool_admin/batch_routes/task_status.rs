//! `GET /api/admin/pool/{provider_id}/keys/batch-delete-task/{task_id}`.
//!
//! The three checks the app used to run here — "the task exists", "it belongs to
//! this provider", "404 with this exact detail otherwise" — are the whole route,
//! and the task map is already on the trait as `get_provider_delete_task`, so no
//! new capability is needed.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};

use super::{
    admin_pool_batch_delete_task_parts, attach_admin_pool_batch_delete_task_terminal_audit,
    build_admin_pool_batch_delete_task_payload, build_admin_pool_error_response,
};
use crate::host::ProviderHost;

const ADMIN_POOL_BATCH_DELETE_TASK_NOT_FOUND_DETAIL: &str = "批量删除任务不存在";

pub(super) async fn build_admin_pool_batch_delete_task_status_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some((provider_id, task_id)) = admin_pool_batch_delete_task_parts(request_context.path())
    else {
        return Ok(build_admin_pool_error_response(
            http::StatusCode::NOT_FOUND,
            ADMIN_POOL_BATCH_DELETE_TASK_NOT_FOUND_DETAIL,
        ));
    };
    let Some(task) = state.get_provider_delete_task(&task_id) else {
        return Ok(build_admin_pool_error_response(
            http::StatusCode::NOT_FOUND,
            ADMIN_POOL_BATCH_DELETE_TASK_NOT_FOUND_DETAIL,
        ));
    };
    if task.provider_id != provider_id {
        return Ok(build_admin_pool_error_response(
            http::StatusCode::NOT_FOUND,
            ADMIN_POOL_BATCH_DELETE_TASK_NOT_FOUND_DETAIL,
        ));
    }

    Ok(attach_admin_pool_batch_delete_task_terminal_audit(
        state,
        &provider_id,
        &task_id,
        task.status.as_str(),
        Json(build_admin_pool_batch_delete_task_payload(&task)).into_response(),
    ))
}
