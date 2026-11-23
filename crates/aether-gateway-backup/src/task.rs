use std::fmt;
use std::future::Future;
use std::time::Duration;

use aether_domain_system::export::SystemExportMode;
use aether_domain_system::import_lock::execute_admin_system_import_exclusively;
use aether_domain_values::system::admin_system_config_default_value;
use aether_contracts::ContractError;
use aether_data_contracts::repository::background_tasks::{
    BackgroundTaskKind, BackgroundTaskListQuery, BackgroundTaskStatus, StoredBackgroundTaskRun,
    UpsertBackgroundTaskRun,
};
use aether_runtime_state::RuntimeLockLease;
use aether_system_config::decrypt_or_migrate_system_config_secret;
use aether_task_runtime::{
    append_event_with_logging, build_task_run_id, spawn_fire_and_forget, task_definition,
    update_run_status, upsert_run_with_logging, TASK_KEY_SYSTEM_S3_BACKUP,
};
use axum::http::StatusCode;
use chrono::Utc;
use futures_util::FutureExt;
use serde::Serialize;
use serde_json::{json, Map, Value};
use tokio::task::{JoinError, JoinHandle};
use tracing::warn;

use crate::config::S3BackupConfig;
use crate::executor::{run_backup_with_store, BackupRunResult};
use crate::host::{data_layer_error, BackupHost};
use crate::scopes::BackupScope;
use crate::store::ObjectStoreS3BackupStore;

const S3_BACKUP_CONFIG_KEYS: &[&str] = &[
    "backup_s3_enabled",
    "backup_s3_scope",
    "backup_s3_endpoint",
    "backup_s3_region",
    "backup_s3_user_agent",
    "backup_s3_bucket",
    "backup_s3_prefix",
    "backup_s3_access_key_id",
    "backup_s3_secret_access_key",
    "backup_s3_path_style",
    "backup_s3_compression",
    "backup_s3_schedule_unit",
    "backup_s3_schedule_interval",
    "backup_s3_schedule_minute",
    "backup_s3_schedule_hour",
    "backup_s3_schedule_weekday",
    "backup_s3_schedule_month_day",
    "backup_s3_retention_count",
];

const S3_BACKUP_QUEUED_MESSAGE: &str = "S3 备份任务已提交";
/// The detail every dependency failure is answered with.
///
/// Public because the app's tests assert that a lock or connection failure never
/// reaches the operator verbatim; the string is the contract they assert on.
pub const S3_BACKUP_INTERNAL_ERROR_DETAIL: &str = "S3 备份服务暂时不可用";
const S3_BACKUP_TASK_FAILURE_CODE: &str = "s3_backup_failed";
const S3_BACKUP_SLOT_RECORD_FAILURE_CODE: &str = "s3_backup_slot_record_failed";
const S3_BACKUP_TASK_LOCK_KEY: &str = "task_runtime:lock:system.s3.backup";
const S3_BACKUP_TASK_LOCK_TTL: Duration = Duration::from_secs(60 * 60 * 6);
const S3_BACKUP_TASK_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(60 * 5);
/// How long a queued/running run blocks a new one.
///
/// Public because the app's stale-run fixture has to age a run past this window,
/// and a second copy of the number would drift.
pub const S3_BACKUP_ACTIVE_TASK_STALE_AFTER_SECS: u64 = 60 * 60 * 6;

#[derive(Debug, Clone, Serialize)]
pub struct S3BackupTaskStart {
    pub(crate) id: String,
    pub(crate) task_key: &'static str,
    pub(crate) status: &'static str,
    pub(crate) progress_message: &'static str,
}

#[derive(Debug, Clone)]
pub struct S3BackupTaskError {
    status: StatusCode,
    detail: String,
}

enum BackupLockRenewalFailure<E> {
    Lost,
    Backend(E),
}

enum BackupLockRaceOutcome<T> {
    BackupCompleted(T),
    LeaseLost(Result<(), JoinError>),
}

impl S3BackupTaskError {
    fn bad_request(detail: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            detail: detail.into(),
        }
    }

    fn internal(detail: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            detail: detail.into(),
        }
    }

    fn service_unavailable(detail: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            detail: detail.into(),
        }
    }

    fn conflict(detail: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            detail: detail.into(),
        }
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for S3BackupTaskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.detail)
    }
}

impl std::error::Error for S3BackupTaskError {}

impl From<ContractError> for S3BackupTaskError {
    fn from(_error: ContractError) -> Self {
        warn!(
            error_category = "dependency_failed",
            "S3 backup dependency failed"
        );
        Self::internal(S3_BACKUP_INTERNAL_ERROR_DETAIL)
    }
}

pub async fn start_s3_backup_task<H>(
    state: H,
    trigger: &str,
    created_by: Option<&str>,
) -> Result<S3BackupTaskStart, S3BackupTaskError>
where
    H: BackupHost + Clone + 'static,
{
    start_s3_backup_task_with_slot(state, trigger, created_by, None).await
}

pub async fn start_s3_backup_task_for_schedule<H>(
    state: H,
    scheduled_slot: String,
) -> Result<S3BackupTaskStart, S3BackupTaskError>
where
    H: BackupHost + Clone + 'static,
{
    start_s3_backup_task_with_slot(state, "scheduled", None, Some(scheduled_slot)).await
}

async fn start_s3_backup_task_with_slot<H>(
    state: H,
    trigger: &str,
    created_by: Option<&str>,
    scheduled_slot: Option<String>,
) -> Result<S3BackupTaskStart, S3BackupTaskError>
where
    H: BackupHost + Clone + 'static,
{
    let config = load_s3_backup_config_for_run(&state).await?;
    ensure_background_task_storage(&state)?;
    let lock = acquire_s3_backup_task_lock(&state).await?;
    let active_run_exists = match has_active_s3_backup_task(&state).await {
        Ok(value) => value,
        Err(error) => {
            release_s3_backup_task_lock(&state, lock).await;
            return Err(error);
        }
    };
    if active_run_exists {
        release_s3_backup_task_lock(&state, lock).await;
        return Err(S3BackupTaskError::conflict(
            "已有 S3 备份任务正在执行，请等待当前任务完成后再试",
        ));
    }

    let run_id = build_task_run_id();
    let created_at = Utc::now();
    let max_attempts = task_definition(TASK_KEY_SYSTEM_S3_BACKUP)
        .map(|item| item.retry_policy.max_attempts)
        .unwrap_or(1);

    let run = UpsertBackgroundTaskRun {
        id: run_id.clone(),
        task_key: TASK_KEY_SYSTEM_S3_BACKUP.to_string(),
        kind: BackgroundTaskKind::Scheduled,
        trigger: trigger.to_string(),
        status: BackgroundTaskStatus::Queued,
        attempt: 1,
        max_attempts,
        owner_instance: Some(state.local_instance_id().to_string()),
        progress_percent: 0,
        progress_message: Some(S3_BACKUP_QUEUED_MESSAGE.to_string()),
        payload_json: Some(s3_backup_task_payload_json(
            &config,
            trigger,
            scheduled_slot.as_deref(),
        )),
        result_json: None,
        error_message: None,
        cancel_requested: false,
        created_by: Some(created_by.unwrap_or("admin").to_string()),
        created_at,
        started_at: None,
        finished_at: None,
        updated_at: created_at,
    };
    if upsert_run_with_logging(&state, run).await.is_none() {
        release_s3_backup_task_lock(&state, lock).await;
        return Err(S3BackupTaskError::service_unavailable(
            "无法创建 S3 备份后台任务记录，请检查后台任务存储是否可用",
        ));
    }
    append_event_with_logging(
        &state,
        &run_id,
        "queued",
        "S3 backup task queued",
        Some(json!({ "trigger": trigger })),
    )
    .await;

    spawn_s3_backup_worker(state, run_id.clone(), config, lock, scheduled_slot);

    Ok(S3BackupTaskStart {
        id: run_id,
        task_key: TASK_KEY_SYSTEM_S3_BACKUP,
        status: BackgroundTaskStatus::Queued.as_database(),
        progress_message: S3_BACKUP_QUEUED_MESSAGE,
    })
}

fn s3_backup_task_payload_json(
    config: &S3BackupConfig,
    trigger: &str,
    scheduled_slot: Option<&str>,
) -> Value {
    let mut payload = json!({
        "scope": config.scope.as_config_value(),
        "compression": config.compression.clone(),
        "trigger": trigger,
    });
    if let Some(scheduled_slot) = scheduled_slot {
        payload["scheduled_slot"] = Value::String(scheduled_slot.to_string());
    }
    payload
}

fn spawn_s3_backup_worker<H>(
    state: H,
    run_id: String,
    config: S3BackupConfig,
    lock: RuntimeLockLease,
    scheduled_slot: Option<String>,
) where
    H: BackupHost + Clone + 'static,
{
    spawn_fire_and_forget("task-runtime-system-s3-backup", async move {
        let state_for_worker = state.clone();
        let run_id_for_worker = run_id.clone();
        let result = std::panic::AssertUnwindSafe(run_s3_backup_worker_inner(
            state_for_worker,
            run_id_for_worker,
            config,
            lock.clone(),
            scheduled_slot,
        ))
        .catch_unwind()
        .await;
        if result.is_err() {
            warn!(run_id = %run_id, "S3 backup task panicked");
            let _ = update_run_status(
                &state,
                &run_id,
                BackgroundTaskStatus::Failed,
                Some(100),
                Some("S3 备份任务异常退出".to_string()),
                None,
                Some("background_task_panicked".to_string()),
                None,
                Some(Utc::now()),
            )
            .await;
            append_event_with_logging(&state, &run_id, "failed", "S3 backup task panicked", None)
                .await;
        }

        release_s3_backup_task_lock(&state, lock).await;
    });
}

async fn run_s3_backup_worker_inner<H>(
    state: H,
    run_id: String,
    config: S3BackupConfig,
    lock: RuntimeLockLease,
    scheduled_slot: Option<String>,
) where
    H: BackupHost + Clone + 'static,
{
    let started_at = Utc::now();
    let _ = update_run_status(
        &state,
        &run_id,
        BackgroundTaskStatus::Running,
        Some(5),
        Some("S3 备份任务开始执行".to_string()),
        None,
        None,
        Some(started_at),
        None,
    )
    .await;
    append_event_with_logging(&state, &run_id, "running", "S3 backup task started", None).await;

    let heartbeat = spawn_s3_backup_task_heartbeat(state.clone(), run_id.clone(), lock.clone());
    let result = match race_backup_with_lock_heartbeat(
        run_s3_backup_once(&state, &config),
        heartbeat,
    )
    .await
    {
        BackupLockRaceOutcome::BackupCompleted(result) => {
            match require_successful_backup_lock_renewal(
                state
                    .runtime()
                    .lock_renew(&lock, S3_BACKUP_TASK_LOCK_TTL)
                    .await,
            ) {
                Ok(()) => result,
                Err(BackupLockRenewalFailure::Lost) => {
                    warn!(
                        run_id = %run_id,
                        lock_key = %lock.key,
                        "S3 backup task lost its distributed lock before publishing completion"
                    );
                    Err(S3BackupTaskError::service_unavailable(
                        "S3 备份任务锁已失效，任务完成状态未发布",
                    ))
                }
                Err(BackupLockRenewalFailure::Backend(error)) => {
                    warn!(
                        run_id = %run_id,
                        lock_key = %lock.key,
                        error = %error,
                        "S3 backup task could not verify its distributed lock before publishing completion"
                    );
                    Err(S3BackupTaskError::service_unavailable(
                        "无法确认 S3 备份任务锁所有权，任务完成状态未发布",
                    ))
                }
            }
        }
        BackupLockRaceOutcome::LeaseLost(heartbeat_result) => {
            match heartbeat_result {
                Ok(()) => warn!(
                    run_id = %run_id,
                    "S3 backup task stopped after losing its distributed lock"
                ),
                Err(error) => warn!(
                    run_id = %run_id,
                    error = %error,
                    "S3 backup lock heartbeat task failed"
                ),
            }
            Err(S3BackupTaskError::service_unavailable(
                "S3 备份任务锁已失效，任务已停止",
            ))
        }
    };

    match result {
        Ok(result) => {
            if let Some(slot) = scheduled_backup_slot_to_record(scheduled_slot.as_deref(), true) {
                if record_scheduled_backup_slot(&state, &slot).await.is_err() {
                    warn!(
                        error_category = "slot_record_failed",
                        run_id = %run_id,
                        "S3 backup slot record failed"
                    );
                    let _ = update_run_status(
                        &state,
                        &run_id,
                        BackgroundTaskStatus::Failed,
                        Some(100),
                        Some("S3 备份任务完成，但记录调度时间失败".to_string()),
                        None,
                        Some(S3_BACKUP_SLOT_RECORD_FAILURE_CODE.to_string()),
                        None,
                        Some(Utc::now()),
                    )
                    .await;
                    append_event_with_logging(
                        &state,
                        &run_id,
                        "failed",
                        "S3 backup slot record failed",
                        Some(json!({ "error_code": S3_BACKUP_SLOT_RECORD_FAILURE_CODE })),
                    )
                    .await;
                    return;
                }
            }
            let result_json = backup_run_result_json(&result);
            let _ = update_run_status(
                &state,
                &run_id,
                BackgroundTaskStatus::Succeeded,
                Some(100),
                Some("S3 备份任务完成".to_string()),
                Some(result_json.clone()),
                None,
                None,
                Some(Utc::now()),
            )
            .await;
            append_event_with_logging(
                &state,
                &run_id,
                "succeeded",
                "S3 backup task completed",
                Some(result_json),
            )
            .await;
        }
        Err(_) => {
            warn!(
                error_category = "backup_execution_failed",
                run_id = %run_id,
                "S3 backup task failed"
            );
            let _ = update_run_status(
                &state,
                &run_id,
                BackgroundTaskStatus::Failed,
                Some(100),
                Some("S3 备份任务失败".to_string()),
                None,
                Some(S3_BACKUP_TASK_FAILURE_CODE.to_string()),
                None,
                Some(Utc::now()),
            )
            .await;
            append_event_with_logging(
                &state,
                &run_id,
                "failed",
                "S3 backup task failed",
                Some(json!({ "error_code": S3_BACKUP_TASK_FAILURE_CODE })),
            )
            .await;
        }
    }
}

async fn race_backup_with_lock_heartbeat<F, T>(
    backup: F,
    mut heartbeat: JoinHandle<()>,
) -> BackupLockRaceOutcome<T>
where
    F: Future<Output = T>,
{
    tokio::pin!(backup);
    tokio::select! {
        biased;
        heartbeat_result = &mut heartbeat => {
            BackupLockRaceOutcome::LeaseLost(heartbeat_result)
        }
        result = &mut backup => {
            heartbeat.abort();
            let _ = heartbeat.await;
            BackupLockRaceOutcome::BackupCompleted(result)
        }
    }
}

fn require_successful_backup_lock_renewal<E>(
    result: Result<bool, E>,
) -> Result<(), BackupLockRenewalFailure<E>> {
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(BackupLockRenewalFailure::Lost),
        Err(error) => Err(BackupLockRenewalFailure::Backend(error)),
    }
}

fn spawn_s3_backup_task_heartbeat<H>(
    state: H,
    run_id: String,
    lock: RuntimeLockLease,
) -> tokio::task::JoinHandle<()>
where
    H: BackupHost + 'static,
{
    spawn_fire_and_forget("task-runtime-system-s3-backup-heartbeat", async move {
        let mut interval = tokio::time::interval(S3_BACKUP_TASK_HEARTBEAT_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        interval.tick().await;
        loop {
            interval.tick().await;
            match require_successful_backup_lock_renewal(
                state
                    .runtime()
                    .lock_renew(&lock, S3_BACKUP_TASK_LOCK_TTL)
                    .await,
            ) {
                Ok(()) => {}
                Err(BackupLockRenewalFailure::Lost) => {
                    warn!(
                        run_id = %run_id,
                        lock_key = %lock.key,
                        "S3 backup task distributed lock is no longer owned"
                    );
                    return;
                }
                Err(BackupLockRenewalFailure::Backend(error)) => {
                    warn!(
                        run_id = %run_id,
                        lock_key = %lock.key,
                        error = %error,
                        "S3 backup task distributed lock renewal failed"
                    );
                    return;
                }
            }
            let _ = update_run_status(
                &state,
                &run_id,
                BackgroundTaskStatus::Running,
                Some(50),
                Some("S3 备份任务执行中".to_string()),
                None,
                None,
                None,
                None,
            )
            .await;
        }
    })
}

fn scheduled_backup_slot_to_record(
    scheduled_slot: Option<&str>,
    task_succeeded: bool,
) -> Option<String> {
    if !task_succeeded {
        return None;
    }
    scheduled_slot
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

/// Record the schedule slot a successful scheduled run covered.
///
/// Public although the run path is its only caller: the app's process-level test
/// drives it directly to assert the slot lands under [`crate::S3_BACKUP_LAST_SLOT_KEY`],
/// and the key is a `const` rather than a literal there.
pub async fn record_scheduled_backup_slot<H>(
    state: &H,
    scheduled_slot: &str,
) -> Result<(), ContractError>
where
    H: BackupHost,
{
    state
        .upsert_system_config_json_value(
            crate::S3_BACKUP_LAST_SLOT_KEY,
            &Value::String(scheduled_slot.to_string()),
            None,
        )
        .await?;
    Ok(())
}

fn ensure_background_task_storage<H>(state: &H) -> Result<(), S3BackupTaskError>
where
    H: BackupHost,
{
    if state.data().has_background_task_reader() && state.data().has_background_task_writer() {
        return Ok(());
    }

    Err(S3BackupTaskError::service_unavailable(
        "当前节点未启用后台任务存储，无法提交 S3 备份任务",
    ))
}

async fn acquire_s3_backup_task_lock<H>(state: &H) -> Result<RuntimeLockLease, S3BackupTaskError>
where
    H: BackupHost,
{
    match state
        .runtime()
        .lock_try_acquire(
            S3_BACKUP_TASK_LOCK_KEY,
            state.local_instance_id(),
            S3_BACKUP_TASK_LOCK_TTL,
        )
        .await
    {
        Ok(Some(lock)) => Ok(lock),
        Ok(None) => Err(S3BackupTaskError::conflict(
            "已有 S3 备份任务正在执行，请等待当前任务完成后再试",
        )),
        Err(_) => {
            warn!(
                error_category = "lock_acquisition_failed",
                "S3 backup task lock acquisition failed"
            );
            Err(S3BackupTaskError::service_unavailable(
                "无法获取 S3 备份任务锁，请稍后重试",
            ))
        }
    }
}

async fn release_s3_backup_task_lock<H>(state: &H, lock: RuntimeLockLease)
where
    H: BackupHost,
{
    let _ = state.runtime().lock_release(&lock).await;
}

/// Whether a queued or running backup is still live.
///
/// Public for the same reason as [`record_scheduled_backup_slot`]: the app's
/// tests need the stale/cancelled run fixtures to reach it, and a crate-side
/// host would have to answer all 45 `SystemHost` methods to get there.
pub async fn has_active_s3_backup_task<H>(state: &H) -> Result<bool, S3BackupTaskError>
where
    H: BackupHost,
{
    let now = Utc::now();
    for status in [BackgroundTaskStatus::Queued, BackgroundTaskStatus::Running] {
        let page = state
            .data()
            .list_background_task_runs(&BackgroundTaskListQuery {
                task_key_substring: Some(TASK_KEY_SYSTEM_S3_BACKUP.to_string()),
                kind: Some(BackgroundTaskKind::Scheduled),
                status: Some(status),
                trigger: None,
                offset: 0,
                limit: 100,
            })
            .await
            .map_err(data_layer_error)?;
        if page
            .items
            .iter()
            .any(|run| is_blocking_active_s3_backup_run(run, status, now))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn is_blocking_active_s3_backup_run(
    run: &StoredBackgroundTaskRun,
    status: BackgroundTaskStatus,
    now: chrono::DateTime<Utc>,
) -> bool {
    run.task_key == TASK_KEY_SYSTEM_S3_BACKUP
        && run.kind == BackgroundTaskKind::Scheduled
        && run.status == status
        && !run.cancel_requested
        && now.signed_duration_since(run.updated_at)
            < chrono::Duration::seconds(
                i64::try_from(S3_BACKUP_ACTIVE_TASK_STALE_AFTER_SECS).unwrap_or(i64::MAX),
            )
}

async fn run_s3_backup_once<H>(
    state: &H,
    config: &S3BackupConfig,
) -> Result<BackupRunResult, S3BackupTaskError>
where
    H: BackupHost,
{
    let Some(encryption_secret) = effective_backup_encryption_secret(state) else {
        return Err(S3BackupTaskError::service_unavailable(
            "S3 备份需要 AETHER_BACKUP_ENCRYPTION_KEY 或可用的数据加密密钥",
        ));
    };
    let payload = build_s3_backup_payload_exclusively(state, config.scope).await?;
    let store = ObjectStoreS3BackupStore::from_config(config).map_err(|_| {
        warn!(
            error_category = "object_store_initialization_failed",
            "S3 backup object store initialization failed"
        );
        S3BackupTaskError::internal(S3_BACKUP_INTERNAL_ERROR_DETAIL)
    })?;
    run_backup_with_store(config, &store, payload, Utc::now(), &encryption_secret)
        .await
        .map_err(|_| {
            warn!(
                error_category = "backup_execution_failed",
                "S3 backup execution failed"
            );
            S3BackupTaskError::internal(S3_BACKUP_INTERNAL_ERROR_DETAIL)
        })
}

/// Build the export document for `scope` while holding the system-import lease.
///
/// Public for the app's overlap test: "a backup snapshot must not run while a
/// system import holds the lease" is process behaviour, so it is asserted from
/// the app against its real host.
pub async fn build_s3_backup_payload_exclusively<H>(
    state: &H,
    scope: BackupScope,
) -> Result<Value, S3BackupTaskError>
where
    H: BackupHost,
{
    execute_admin_system_import_exclusively(state, async {
        match scope {
            BackupScope::Config => {
                state
                    .build_admin_system_config_export_payload(SystemExportMode::RecoveryBackup)
                    .await
            }
            BackupScope::Users => {
                state
                    .build_admin_system_users_export_payload(SystemExportMode::RecoveryBackup)
                    .await
            }
            BackupScope::Data => {
                state
                    .build_admin_system_data_export_payload(SystemExportMode::RecoveryBackup)
                    .await
            }
        }
    })
    .await
    .map_err(|error| {
        warn!(
            error_category = "system_import_coordination_failed",
            lock_error = ?error,
            "S3 backup snapshot could not acquire or retain the system import lock"
        );
        S3BackupTaskError::service_unavailable(S3_BACKUP_INTERNAL_ERROR_DETAIL)
    })?
    .map_err(S3BackupTaskError::from)
}

fn effective_backup_encryption_secret<H>(state: &H) -> Option<String>
where
    H: BackupHost,
{
    std::env::var("AETHER_BACKUP_ENCRYPTION_KEY")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            state
                .encryption_key()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned)
        })
}

async fn load_s3_backup_config_for_run<H>(state: &H) -> Result<S3BackupConfig, S3BackupTaskError>
where
    H: BackupHost,
{
    let mut values = load_s3_backup_config_values(state).await?;
    values.insert("backup_s3_enabled".to_string(), Value::Bool(true));
    S3BackupConfig::from_json_map(&values)
        .map_err(|error| S3BackupTaskError::bad_request(format!("S3 备份配置无效：{error}")))
}

pub async fn load_s3_backup_config_values<H>(
    state: &H,
) -> Result<Map<String, Value>, S3BackupTaskError>
where
    H: BackupHost,
{
    let mut values = Map::new();
    for key in S3_BACKUP_CONFIG_KEYS {
        let value = state
            .read_system_config_value(key)
            .await
            .map_err(S3BackupTaskError::from)?
            .or_else(|| admin_system_config_default_value(key));
        if let Some(value) = value {
            let value = if *key == "backup_s3_secret_access_key" {
                decrypt_s3_secret_access_key(state, value).await?
            } else {
                value
            };
            values.insert((*key).to_string(), value);
        }
    }
    Ok(values)
}

async fn decrypt_s3_secret_access_key<H>(
    state: &H,
    value: Value,
) -> Result<Value, S3BackupTaskError>
where
    H: BackupHost,
{
    let Some(stored_value) = value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(value);
    };
    let plaintext = decrypt_or_migrate_system_config_secret(
        state,
        "backup_s3_secret_access_key",
        stored_value.to_string(),
    )
    .await
    .map_err(|_| {
        S3BackupTaskError::bad_request(
            "S3 备份配置无效：Secret Access Key（访问密钥）无法解密，请重新填写",
        )
    })?;
    Ok(Value::String(plaintext))
}

fn backup_run_result_json(result: &BackupRunResult) -> Value {
    json!({
        "scope": result.scope.as_config_value(),
        "bytes": result.bytes,
        "sha256": result.sha256,
        "export_version": result.export_version,
        "exported_at": result.exported_at,
        "compression": result.compression,
        "encryption": result.encryption,
        "retention_cleanup_candidates": result.retention_cleanup_candidates,
        "versioned_storage_cleanup_required": result.versioned_storage_cleanup_required,
    })
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use aether_contracts::ContractError;

    use crate::config::S3BackupConfig;

    #[test]
    fn backup_lock_renewal_requires_ownership_and_preserves_backend_errors() {
        assert!(matches!(
            super::require_successful_backup_lock_renewal::<Infallible>(Ok(true)),
            Ok(())
        ));
        assert!(matches!(
            super::require_successful_backup_lock_renewal::<Infallible>(Ok(false)),
            Err(super::BackupLockRenewalFailure::Lost)
        ));
        assert!(matches!(
            super::require_successful_backup_lock_renewal(Err("redis unavailable")),
            Err(super::BackupLockRenewalFailure::Backend(
                "redis unavailable"
            ))
        ));
    }

    #[tokio::test]
    async fn lost_backup_lock_stops_race_without_publishing_backup_result() {
        let destructive_stage_reached = Arc::new(AtomicBool::new(false));
        let destructive_stage_for_backup = Arc::clone(&destructive_stage_reached);
        let backup = async move {
            std::future::pending::<()>().await;
            destructive_stage_for_backup.store(true, Ordering::Release);
            Ok::<(), super::S3BackupTaskError>(())
        };
        let heartbeat = tokio::spawn(async {});
        let outcome = super::race_backup_with_lock_heartbeat(backup, heartbeat).await;
        assert!(matches!(
            outcome,
            super::BackupLockRaceOutcome::LeaseLost(Ok(()))
        ));
        assert!(!destructive_stage_reached.load(Ordering::Acquire));
    }

    #[tokio::test]
    async fn completed_heartbeat_wins_when_backup_completion_is_also_ready() {
        let heartbeat = tokio::spawn(async {});
        tokio::task::yield_now().await;

        let outcome = super::race_backup_with_lock_heartbeat(async { 42_u8 }, heartbeat).await;

        assert!(matches!(
            outcome,
            super::BackupLockRaceOutcome::LeaseLost(Ok(()))
        ));
    }

    /// The stored config fixture the app's own tests use, in the shape
    /// `S3BackupConfig::from_json_map` consumes. Written out here rather than
    /// reached through `load_s3_backup_config_values`, which needs a host: the
    /// assertion is about the *payload* shaping, and the decrypt-on-load path is
    /// covered by the app's process-level tests.
    fn valid_s3_backup_config_values() -> serde_json::Map<String, serde_json::Value> {
        [
            (
                "backup_s3_endpoint".to_string(),
                serde_json::json!("https://s3.example.com"),
            ),
            (
                "backup_s3_bucket".to_string(),
                serde_json::json!("aether-backups"),
            ),
            ("backup_s3_prefix".to_string(), serde_json::json!("prod/")),
            (
                "backup_s3_access_key_id".to_string(),
                serde_json::json!("access-key-id"),
            ),
            (
                "backup_s3_secret_access_key".to_string(),
                serde_json::json!("encrypted-secret-placeholder"),
            ),
        ]
        .into_iter()
        .collect()
    }

    #[test]
    fn queued_s3_backup_task_payload_does_not_include_secret() {
        let values = valid_s3_backup_config_values();
        let config =
            S3BackupConfig::from_json_map(&values).expect("config should parse for payload test");

        let payload = super::s3_backup_task_payload_json(&config, "manual", None);

        assert!(payload.get("bucket").is_none());
        assert!(payload.get("prefix").is_none());
        assert_eq!(payload["scope"], serde_json::json!("data"));
        assert_eq!(payload["trigger"], serde_json::json!("manual"));
        assert!(!payload.to_string().contains("secret"));
    }

    #[test]
    fn contract_dependency_errors_are_not_exposed_to_backup_clients() {
        let error = super::S3BackupTaskError::from(ContractError::Internal(
            "postgresql://admin:database-secret@db.internal/aether".to_string(),
        ));

        assert_eq!(
            error.status(),
            axum::http::StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(error.detail(), super::S3_BACKUP_INTERNAL_ERROR_DETAIL);
        assert!(!error.detail().contains("database-secret"));
    }

    #[test]
    fn scheduled_backup_slot_records_only_successful_scheduled_runs() {
        assert_eq!(
            super::scheduled_backup_slot_to_record(Some("days:2026-05-24T19:00:00Z"), true),
            Some("days:2026-05-24T19:00:00Z".to_string())
        );
        assert_eq!(
            super::scheduled_backup_slot_to_record(Some("days:2026-05-24T19:00:00Z"), false),
            None
        );
        assert_eq!(super::scheduled_backup_slot_to_record(None, true), None);
        assert_eq!(
            super::scheduled_backup_slot_to_record(Some("  "), true),
            None
        );
    }
}
