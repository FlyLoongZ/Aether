//! The batch-delete-task vocabulary the pool routes share.
//!
//! Three things, all of them the console's wire contract rather than behaviour:
//! the `(provider_id, task_id)` pair parsed out of the status path, the payload
//! one task renders as, and the terminal-state audit tag.
//!
//! The task type is [`ProviderDeleteTaskState`](aether_task_runtime::ProviderDeleteTaskState),
//! the one the app's background runtime also writes.

use aether_admin_api::AdminAppState;
use aether_domain_values::provider::pool as admin_provider_pool_pure;
use aether_gateway_handler_support::admin_audit::attach_admin_audit_response;
use aether_task_runtime::ProviderDeleteTaskState;
use axum::{body::Body, response::Response};

pub(crate) use aether_domain_values::provider::pool::{
    admin_pool_batch_delete_task_parts, AdminPoolBatchActionRequest, AdminPoolBatchImportRequest,
};

use crate::host::ProviderHost;

pub(crate) fn build_admin_pool_batch_delete_task_payload(
    task: &ProviderDeleteTaskState,
) -> serde_json::Value {
    admin_provider_pool_pure::build_admin_pool_batch_delete_task_payload(
        &task.task_id,
        &task.provider_id,
        &task.status,
        &task.stage,
        task.total_keys,
        task.deleted_keys,
        task.total_endpoints,
        task.deleted_endpoints,
        &task.message,
    )
}

/// Tag a terminal-state view of one batch delete so the audit middleware drains
/// it.
///
/// `task_status` is the task's own string vocabulary (`completed` / `failed`);
/// every other value means "not terminal yet" and leaves the response alone.
pub(crate) fn attach_admin_pool_batch_delete_task_terminal_audit<H: ProviderHost + ?Sized>(
    _state: &AdminAppState<'_, H>,
    provider_id: &str,
    task_id: &str,
    task_status: &str,
    response: Response<Body>,
) -> Response<Body> {
    match task_status {
        "completed" => attach_admin_audit_response(
            response,
            "admin_pool_batch_delete_task_completed_viewed",
            "view_pool_batch_delete_task_terminal_state",
            "provider_key_batch_delete_task",
            &format!("{provider_id}:{task_id}"),
        ),
        "failed" => attach_admin_audit_response(
            response,
            "admin_pool_batch_delete_task_failed_viewed",
            "view_pool_batch_delete_task_terminal_state",
            "provider_key_batch_delete_task",
            &format!("{provider_id}:{task_id}"),
        ),
        _ => response,
    }
}
