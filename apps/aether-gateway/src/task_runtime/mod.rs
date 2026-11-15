//! Task registry, run journal, and worker spawning — the gateway half.
//!
//! Everything that is host-neutral lives in `aether-task-runtime`: the task keys
//! and their retry policies (`registry`), the run-journal policy (`journal`),
//! and the supervisor. This module re-exports those under
//! `crate::task_runtime::…` so call sites did not have to move, and keeps the
//! three things that are genuinely about *this* host:
//!
//! * [`spawn_singleton_worker`] — binds a worker to the gateway's
//!   `RuntimeState` and instance id, through `aether-gateway-workers`.
//! * [`set_cancel_signal`] — writes the cancel flag into the gateway's
//!   runtime KV.
//! * [`submit_provider_delete_task`] — admin-API specific: it reads the provider
//!   catalog, reserves a local task entry, and spawns the delete worker.
//!
//! `AppState` implements the crate's `BackgroundTaskJournal` in [`journal`], so
//! the crate's run-recording helpers take `&AppState` without knowing what it
//! is.

use std::future::Future;

use aether_data_contracts::repository::background_tasks::{
    BackgroundTaskKind, BackgroundTaskStatus, UpsertBackgroundTaskRun,
};
use aether_runtime::task::spawn_named;
use tokio::task::JoinHandle;
use tracing::warn;
use uuid::Uuid;

use crate::{AppState, GatewayError};

mod journal;

pub(crate) use aether_task_runtime::registry::*;
pub(crate) use aether_task_runtime::{
    append_event_with_logging, build_task_run_id, now_unix_secs, spawn_fire_and_forget,
    spawn_record_worker_boot, task_cancel_kv_key, task_instant, update_run_status,
    upsert_run_with_logging, TaskSupervisor, TaskSupervisorMetrics,
};

const PROVIDER_DELETE_LOCK_TTL_SECS: u64 = 60 * 60 * 6;

pub(crate) fn spawn_singleton_worker<F, Fut>(
    app: AppState,
    task_key: &'static str,
    worker: F,
) -> JoinHandle<()>
where
    F: Fn(AppState) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    spawn_singleton_worker_with_context(app, task_key, move |app, _context| worker(app))
}

pub(crate) fn spawn_singleton_worker_with_context<F, Fut>(
    app: AppState,
    task_key: &'static str,
    worker: F,
) -> JoinHandle<()>
where
    F: Fn(AppState, aether_gateway_workers::SingletonWorkerContext) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let runtime_state = app.runtime_state.clone();
    let metrics = app.task_supervisor_metrics.clone();
    let owner = app.local_instance_id().to_string();
    aether_gateway_workers::spawn_singleton_worker_with_context(
        runtime_state,
        metrics,
        owner,
        task_key,
        aether_gateway_workers::SingletonWorkerConfig::default(),
        move |context| worker(app.clone(), context),
    )
}

pub(crate) async fn set_cancel_signal(app: &AppState, run_id: &str) -> Result<(), GatewayError> {
    app.runtime_kv_setex(&task_cancel_kv_key(run_id), "1", 60 * 60)
        .await
}

pub(crate) async fn submit_provider_delete_task(
    state: &crate::admin_api::AdminAppState<'_>,
    provider_id: &str,
    created_by: Option<&str>,
) -> Result<Option<String>, GatewayError> {
    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(&[provider_id.to_string()])
        .await?
        .into_iter()
        .next()
    else {
        return Ok(None);
    };

    let task_id = Uuid::new_v4().simple().to_string()[..16].to_string();
    let reserved =
        state
            .as_ref()
            .reserve_provider_delete_task(crate::LocalProviderDeleteTaskState {
                task_id: task_id.clone(),
                provider_id: provider.id.clone(),
                status: "pending".to_string(),
                stage: "queued".to_string(),
                total_keys: 0,
                deleted_keys: 0,
                total_endpoints: 0,
                deleted_endpoints: 0,
                message: "delete task submitted".to_string(),
            });
    if reserved.task_id != task_id {
        return Ok(Some(reserved.task_id));
    }

    let app = state.cloned_app();
    let provider_id = provider.id.clone();
    let run_id = task_id.clone();
    let created_at = chrono::Utc::now();
    let max_attempts = task_definition(TASK_KEY_PROVIDER_DELETE)
        .map(|item| item.retry_policy.max_attempts)
        .unwrap_or(1);
    if state.has_background_task_data_writer() {
        let run = UpsertBackgroundTaskRun {
            id: run_id.clone(),
            task_key: TASK_KEY_PROVIDER_DELETE.to_string(),
            kind: BackgroundTaskKind::OnDemand,
            trigger: "manual".to_string(),
            status: BackgroundTaskStatus::Queued,
            attempt: 1,
            max_attempts,
            owner_instance: Some(app.local_instance_id().to_string()),
            progress_percent: 0,
            progress_message: Some("delete task queued".to_string()),
            payload_json: Some(serde_json::json!({ "provider_id": provider_id.clone() })),
            result_json: None,
            error_message: None,
            cancel_requested: false,
            created_by: Some(created_by.unwrap_or("admin").to_string()),
            created_at,
            started_at: None,
            finished_at: None,
            updated_at: created_at,
        };
        let _ = upsert_run_with_logging(&app, run).await;
        append_event_with_logging(
            &app,
            &run_id,
            "queued",
            "provider delete task queued",
            Some(serde_json::json!({ "provider_id": provider_id.clone() })),
        )
        .await;
    }

    spawn_named("task-runtime-provider-delete", async move {
        let lock_key = format!("task_runtime:lock:{TASK_KEY_PROVIDER_DELETE}:{provider_id}");
        let lock_ttl = std::time::Duration::from_secs(PROVIDER_DELETE_LOCK_TTL_SECS);
        let lock = app
            .runtime_state
            .lock_try_acquire(&lock_key, app.local_instance_id(), lock_ttl)
            .await
            .ok()
            .flatten();
        if lock.is_none() {
            app.put_provider_delete_task(crate::LocalProviderDeleteTaskState {
                task_id: run_id.clone(),
                provider_id: provider_id.clone(),
                status: "failed".to_string(),
                stage: "skipped".to_string(),
                total_keys: 0,
                deleted_keys: 0,
                total_endpoints: 0,
                deleted_endpoints: 0,
                message: "provider delete skipped: another node is running this task".to_string(),
            });
            let _ = update_run_status(
                &app,
                &run_id,
                BackgroundTaskStatus::Skipped,
                Some(0),
                Some("provider delete skipped: another node is running this task".to_string()),
                None,
                None,
                None,
                Some(chrono::Utc::now()),
            )
            .await;
            append_event_with_logging(
                &app,
                &run_id,
                "skipped",
                "provider delete skipped by singleton lock",
                None,
            )
            .await;
            return;
        }

        let started_at = chrono::Utc::now();
        let _ = update_run_status(
            &app,
            &run_id,
            BackgroundTaskStatus::Running,
            Some(5),
            Some("provider delete task started".to_string()),
            None,
            None,
            Some(started_at),
            None,
        )
        .await;
        append_event_with_logging(
            &app,
            &run_id,
            "running",
            "provider delete task started",
            None,
        )
        .await;

        let admin_state = crate::admin_api::AdminAppState::new(&app);
        let result = admin_state
            .run_admin_provider_delete_task(&provider_id, &run_id)
            .await;
        match result {
            Ok(task_state) => {
                let _ = update_run_status(
                    &app,
                    &run_id,
                    BackgroundTaskStatus::Succeeded,
                    Some(100),
                    Some(task_state.message.clone()),
                    Some(serde_json::json!({
                        "provider_id": task_state.provider_id,
                        "status": task_state.status,
                        "stage": task_state.stage,
                        "deleted_keys": task_state.deleted_keys,
                        "total_keys": task_state.total_keys,
                        "deleted_endpoints": task_state.deleted_endpoints,
                        "total_endpoints": task_state.total_endpoints,
                        "message": task_state.message,
                    })),
                    None,
                    None,
                    Some(chrono::Utc::now()),
                )
                .await;
                append_event_with_logging(
                    &app,
                    &run_id,
                    "succeeded",
                    "provider delete task completed",
                    None,
                )
                .await;
            }
            Err(_) => {
                warn!(
                    provider_id = %provider_id,
                    error_category = "provider_delete_failed",
                    "gateway admin provider delete task failed"
                );
                app.put_provider_delete_task(crate::LocalProviderDeleteTaskState {
                    task_id: run_id.clone(),
                    provider_id: provider_id.clone(),
                    status: "failed".to_string(),
                    stage: "failed".to_string(),
                    total_keys: 0,
                    deleted_keys: 0,
                    total_endpoints: 0,
                    deleted_endpoints: 0,
                    message: "provider delete failed".to_string(),
                });
                let _ = update_run_status(
                    &app,
                    &run_id,
                    BackgroundTaskStatus::Failed,
                    Some(100),
                    Some("provider delete task failed".to_string()),
                    None,
                    Some("provider_delete_failed".to_string()),
                    None,
                    Some(chrono::Utc::now()),
                )
                .await;
                append_event_with_logging(
                    &app,
                    &run_id,
                    "failed",
                    "provider delete task failed",
                    Some(serde_json::json!({
                        "error_code": "provider_delete_failed"
                    })),
                )
                .await;
            }
        }

        if let Some(lock) = lock {
            let _ = app.runtime_state.lock_release(&lock).await;
        }
    });

    Ok(Some(task_id))
}

#[cfg(test)]
mod worker_boot_registration_tests {
    use std::sync::Arc;

    use aether_data_contracts::repository::background_tasks::{
        BackgroundTaskKind, BackgroundTaskListQuery, BackgroundTaskReadRepository,
    };
    use aether_data_memory::background_tasks::InMemoryBackgroundTaskRepository;

    use super::spawn_record_worker_boot;
    use crate::data::GatewayDataState;
    use crate::AppState;

    #[tokio::test]
    async fn worker_boot_registration_is_shared_without_instance_identifiers() {
        let repository = Arc::new(InMemoryBackgroundTaskRepository::default());
        let state_for = |gateway_instance_id: &str| {
            AppState::new()
                .expect("gateway state should build")
                .with_data_state_for_tests(
                    GatewayDataState::disabled()
                        .with_background_task_repository_for_tests(repository.clone()),
                )
                .with_instance_id(gateway_instance_id)
        };

        spawn_record_worker_boot(
            state_for("gateway-a"),
            "usage.queue.worker",
            BackgroundTaskKind::Daemon,
            "daemon",
        )
        .await
        .expect("gateway-a worker boot recorder should finish");
        spawn_record_worker_boot(
            state_for("gateway-b"),
            "usage.queue.worker",
            BackgroundTaskKind::Daemon,
            "daemon",
        )
        .await
        .expect("gateway-b worker boot recorder should finish");

        let page = repository
            .list_runs(&BackgroundTaskListQuery {
                task_key_substring: Some("usage.queue.worker".to_string()),
                kind: None,
                status: None,
                trigger: None,
                offset: 0,
                limit: 10,
            })
            .await
            .expect("worker boot runs should load");
        assert_eq!(page.total, 1);
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].id, "boot:usage.queue.worker");
        assert_eq!(page.items[0].owner_instance, None);

        let events = repository
            .list_events("boot:usage.queue.worker", 0, 10)
            .await
            .expect("worker boot events should load");
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|event| event.event_type == "worker_boot"));
        assert!(events.iter().all(|event| event.payload_json.is_none()));
    }
}
