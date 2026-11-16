//! The six `/api/admin/tasks/**` route bodies.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::handler_values::query_param_value;
use aether_contracts::{rfc3339_utc, rfc3339_utc_opt, ContractError};
use aether_data_contracts::repository::background_tasks::{
    BackgroundTaskKind, BackgroundTaskListQuery, BackgroundTaskStatus, StoredBackgroundTaskRun,
};
use aether_gateway_handler_support::admin_proxy::mark_sensitive_admin_response_no_store;
use aether_task_runtime::{
    append_event_with_logging, now_unix_secs, task_cancel_kv_key, task_definitions,
    TASK_KEY_PROVIDER_DELETE, TASK_KEY_PROVIDER_OAUTH_BATCH_IMPORT,
};
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::time::Duration;

use crate::host::{data_layer_error, FeaturesHost};

const DEFAULT_PAGE_SIZE: usize = 20;
const MAX_PAGE_SIZE: usize = 100;
const DEFAULT_EVENTS_PAGE_SIZE: usize = 50;

/// How long a cancel flag outlives the request that set it.
///
/// The worker polls it; a run that has not observed the flag inside an hour has
/// already been abandoned by the supervisor, so the flag would only be read by
/// the next job that reuses the id — and run ids are UUIDs.
const TASK_CANCEL_SIGNAL_TTL_SECS: u64 = 60 * 60;

fn build_background_task_list_item(run: &StoredBackgroundTaskRun) -> serde_json::Value {
    json!({
        "id": run.id,
        "task_key": run.task_key,
        "kind": run.kind.as_database(),
        "trigger": run.trigger,
        "status": run.status.as_database(),
        "attempt": run.attempt,
        "max_attempts": run.max_attempts,
        "owner_instance": run.owner_instance,
        "progress_percent": run.progress_percent,
        "progress_message": run.progress_message,
        "has_payload": run.payload_json.is_some(),
        "has_result": run.result_json.is_some(),
        "has_error": run.error_message.is_some(),
        "cancel_requested": run.cancel_requested,
        "created_by": run.created_by,
        "created_at": rfc3339_utc(run.created_at),
        "started_at": rfc3339_utc_opt(run.started_at),
        "finished_at": rfc3339_utc_opt(run.finished_at),
        "updated_at": rfc3339_utc(run.updated_at),
    })
}

pub(crate) async fn maybe_build_local_admin_background_tasks_response<H: FeaturesHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    if request_context.route_family() != Some("tasks_manage") {
        return Ok(None);
    }

    match request_context.route_kind() {
        Some("list_tasks") if request_context.method() == http::Method::GET => {
            let query = request_context.query_string();
            let page = query_param_value(query, "page")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(1)
                .max(1);
            let page_size = query_param_value(query, "page_size")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(DEFAULT_PAGE_SIZE)
                .clamp(1, MAX_PAGE_SIZE);
            let kind = query_param_value(query, "kind")
                .map(|value| BackgroundTaskKind::from_database(value.as_str()))
                .transpose()
                .map_err(|err| ContractError::Internal(err.to_string()))?;
            let status = query_param_value(query, "status")
                .map(|value| BackgroundTaskStatus::from_database(value.as_str()))
                .transpose()
                .map_err(|err| ContractError::Internal(err.to_string()))?;
            let trigger = query_param_value(query, "trigger");
            let task_key_substring = query_param_value(query, "task_key");
            let offset = (page - 1).saturating_mul(page_size);
            let response = state
                .data()
                .list_background_task_runs(&BackgroundTaskListQuery {
                    task_key_substring,
                    kind,
                    status,
                    trigger,
                    offset,
                    limit: page_size,
                })
                .await
                .map_err(data_layer_error)?;
            let pages = if response.total == 0 {
                0
            } else {
                response.total.div_ceil(page_size)
            };

            let items = response
                .items
                .iter()
                .map(build_background_task_list_item)
                .collect::<Vec<_>>();
            let definitions = task_definitions()
                .iter()
                .map(|definition| {
                    json!({
                        "task_key": definition.key,
                        "kind": definition.kind.as_str(),
                        "trigger": definition.trigger,
                        "max_attempts": definition.retry_policy.max_attempts,
                        "singleton": definition.singleton,
                        "persist_history": definition.persist_history,
                    })
                })
                .collect::<Vec<_>>();

            return Ok(Some(
                Json(json!({
                    "items": items,
                    "total": response.total,
                    "page": page,
                    "page_size": page_size,
                    "pages": pages,
                    "definitions": definitions,
                }))
                .into_response(),
            ));
        }
        Some("stats") if request_context.method() == http::Method::GET => {
            let stats = state
                .data()
                .summarize_background_task_runs()
                .await
                .map_err(data_layer_error)?;
            return Ok(Some(
                Json(json!({
                    "total": stats.total,
                    "running_count": stats.running_count,
                    "by_status": stats.by_status,
                    "by_kind": stats.by_kind,
                    "registered_tasks": task_definitions().len(),
                }))
                .into_response(),
            ));
        }
        Some("detail") if request_context.method() == http::Method::GET => {
            let Some(run_id) = task_id_from_path(request_context.path()) else {
                return Ok(Some(
                    (
                        http::StatusCode::NOT_FOUND,
                        Json(json!({"detail":"Task not found"})),
                    )
                        .into_response(),
                ));
            };
            let Some(run) = state
                .data()
                .find_background_task_run(run_id)
                .await
                .map_err(data_layer_error)?
            else {
                return Ok(Some(
                    (
                        http::StatusCode::NOT_FOUND,
                        Json(json!({"detail":"Task not found"})),
                    )
                        .into_response(),
                ));
            };
            return Ok(Some(mark_sensitive_admin_response_no_store(
                state.attach_admin_audit_response(
                    Json(json!({
                    "id": run.id,
                    "task_key": run.task_key,
                    "kind": run.kind.as_database(),
                    "trigger": run.trigger,
                    "status": run.status.as_database(),
                    "attempt": run.attempt,
                    "max_attempts": run.max_attempts,
                    "owner_instance": run.owner_instance,
                    "progress_percent": run.progress_percent,
                    "progress_message": run.progress_message,
                    "payload": run.payload_json,
                    "result": run.result_json,
                    "error_message": run.error_message,
                    "cancel_requested": run.cancel_requested,
                    "created_by": run.created_by,
                    "created_at": rfc3339_utc(run.created_at),
                    "started_at": rfc3339_utc_opt(run.started_at),
                    "finished_at": rfc3339_utc_opt(run.finished_at),
                    "updated_at": rfc3339_utc(run.updated_at),
                    }))
                    .into_response(),
                    "admin_task_detail_viewed",
                    "view_task_detail",
                    "background_task",
                    run_id,
                ),
            )));
        }
        Some("events") if request_context.method() == http::Method::GET => {
            let Some(run_id) = nested_task_id_from_path(request_context.path(), "/events") else {
                return Ok(Some(
                    (
                        http::StatusCode::NOT_FOUND,
                        Json(json!({"detail":"Task not found"})),
                    )
                        .into_response(),
                ));
            };
            let query = request_context.query_string();
            let page = query_param_value(query, "page")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(1)
                .max(1);
            let page_size = query_param_value(query, "page_size")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(DEFAULT_EVENTS_PAGE_SIZE)
                .clamp(1, MAX_PAGE_SIZE);
            let offset = (page - 1).saturating_mul(page_size);
            let events = state
                .data()
                .list_background_task_events(run_id, offset, page_size)
                .await
                .map_err(data_layer_error)?;
            return Ok(Some(mark_sensitive_admin_response_no_store(
                Json(json!({
                    "items": events.into_iter().map(|event| {
                        json!({
                            "id": event.id,
                            "run_id": event.run_id,
                            "event_type": event.event_type,
                            "message": event.message,
                            "payload": event.payload_json,
                            "created_at": rfc3339_utc(event.created_at),
                        })
                    }).collect::<Vec<_>>(),
                    "page": page,
                    "page_size": page_size,
                }))
                .into_response(),
            )));
        }
        Some("cancel") if request_context.method() == http::Method::POST => {
            let Some(run_id) = nested_task_id_from_path(request_context.path(), "/cancel") else {
                return Ok(Some(
                    (
                        http::StatusCode::NOT_FOUND,
                        Json(json!({"detail":"Task not found"})),
                    )
                        .into_response(),
                ));
            };
            let now = now_unix_secs();
            let cancelled = state
                .data()
                .request_cancel_background_task_run(run_id, now)
                .await
                .map_err(data_layer_error)?;
            if !cancelled {
                return Ok(Some(
                    (
                        http::StatusCode::NOT_FOUND,
                        Json(json!({ "detail": "Task not found" })),
                    )
                        .into_response(),
                ));
            }
            // The flag is best-effort: the database row above is what a worker
            // acts on, and an unavailable runtime KV must not turn a cancel the
            // operator can see into a 500.
            let _ = state
                .runtime()
                .kv_set(
                    &task_cancel_kv_key(run_id),
                    "1",
                    Some(Duration::from_secs(TASK_CANCEL_SIGNAL_TTL_SECS)),
                )
                .await;
            append_event_with_logging(
                state.app(),
                run_id,
                "cancel_requested",
                "cancel requested by admin",
                None,
            )
            .await;
            return Ok(Some(
                state.attach_admin_audit_response(
                    Json(json!({
                        "id": run_id,
                        "status": "cancel_requested",
                        "message": "Task cancellation requested",
                    }))
                    .into_response(),
                    "admin_task_cancel_requested",
                    "cancel_task",
                    "background_task",
                    run_id,
                ),
            ));
        }
        Some("trigger") if request_context.method() == http::Method::POST => {
            let Some(task_key) = nested_task_id_from_path(request_context.path(), "/trigger")
            else {
                return Ok(Some(
                    (
                        http::StatusCode::NOT_FOUND,
                        Json(json!({"detail":"Task not found"})),
                    )
                        .into_response(),
                ));
            };
            let payload = parse_json_payload(request_body)?;
            if task_key == TASK_KEY_PROVIDER_DELETE {
                let provider_id = payload
                    .get("provider_id")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        ContractError::Internal(
                            "admin task trigger provider delete requires provider_id".to_string(),
                        )
                    })?;
                let Some(run_id) = state
                    .submit_provider_delete_task(provider_id, Some("admin"))
                    .await?
                else {
                    return Ok(Some(
                        (
                            http::StatusCode::NOT_FOUND,
                            Json(json!({"detail":"Provider 不存在"})),
                        )
                            .into_response(),
                    ));
                };
                return Ok(Some(
                    state.attach_admin_audit_response(
                        Json(json!({
                            "task_key": task_key,
                            "run_id": run_id,
                            "status": "queued",
                        }))
                        .into_response(),
                        "admin_task_triggered",
                        "trigger_task",
                        "background_task",
                        task_key,
                    ),
                ));
            }
            if task_key == TASK_KEY_PROVIDER_OAUTH_BATCH_IMPORT {
                return Ok(Some(
                    (
                        http::StatusCode::BAD_REQUEST,
                        Json(json!({
                            "detail": "请使用 provider oauth batch import 专用接口触发该任务",
                        })),
                    )
                        .into_response(),
                ));
            }
            return Ok(Some(
                (
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({
                        "detail": format!("Unsupported task_key: {task_key}"),
                    })),
                )
                    .into_response(),
            ));
        }
        _ => {}
    }

    Ok(None)
}

fn task_id_from_path(request_path: &str) -> Option<&str> {
    let task_id = request_path.strip_prefix("/api/admin/tasks/")?;
    if task_id.is_empty() || task_id.contains('/') || task_id == "stats" {
        return None;
    }
    Some(task_id)
}

fn nested_task_id_from_path<'a>(request_path: &'a str, suffix: &str) -> Option<&'a str> {
    let task_id = request_path
        .strip_prefix("/api/admin/tasks/")?
        .strip_suffix(suffix)?;
    if task_id.is_empty() || task_id.contains('/') {
        return None;
    }
    Some(task_id)
}

fn parse_json_payload(request_body: Option<&Bytes>) -> Result<serde_json::Value, ContractError> {
    let Some(body) = request_body else {
        return Ok(json!({}));
    };
    if body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice::<serde_json::Value>(body)
        .map_err(|err| ContractError::Internal(format!("invalid json body: {err}")))
}

#[cfg(test)]
mod tests {
    use super::build_background_task_list_item;
    use aether_data_contracts::repository::background_tasks::{
        BackgroundTaskKind, BackgroundTaskStatus, StoredBackgroundTaskRun,
    };
    use chrono::{DateTime, Utc};
    use serde_json::json;

    fn ts(secs: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(secs, 0).expect("test instant should be representable")
    }

    #[test]
    fn task_list_item_exposes_only_safe_diagnostic_presence_flags() {
        let run = StoredBackgroundTaskRun {
            id: "run-1".to_string(),
            task_key: "provider.oauth.import".to_string(),
            kind: BackgroundTaskKind::OnDemand,
            trigger: "manual".to_string(),
            status: BackgroundTaskStatus::Failed,
            attempt: 1,
            max_attempts: 3,
            owner_instance: Some("gateway-1".to_string()),
            progress_percent: 100,
            progress_message: Some("task failed".to_string()),
            payload_json: Some(json!({"refresh_token": "secret-refresh-token"})),
            result_json: Some(json!({"access_token": "secret-access-token"})),
            error_message: Some("upstream error containing secret-api-key".to_string()),
            cancel_requested: false,
            created_by: Some("admin".to_string()),
            created_at: ts(1),
            started_at: Some(ts(2)),
            finished_at: Some(ts(3)),
            updated_at: ts(3),
        };

        let item = build_background_task_list_item(&run);
        assert_eq!(item["status"], "failed");
        assert_eq!(item["has_payload"], true);
        assert_eq!(item["has_result"], true);
        assert_eq!(item["has_error"], true);
        assert!(item.get("payload").is_none());
        assert!(item.get("result").is_none());
        assert!(item.get("error_message").is_none());

        let serialized = item.to_string();
        for secret in [
            "secret-refresh-token",
            "secret-access-token",
            "secret-api-key",
        ] {
            assert!(!serialized.contains(secret));
        }
    }
}
