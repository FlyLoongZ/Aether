//! Cleanup-run history: the durable record of what maintenance ran, when, and
//! how it ended.
//!
//! Both the history and the vocabulary of an admin purge task live here: the six
//! task kinds, the record shapes they write, and the rule that tells a live
//! `processing` record from the leftover of a dead process. Starting the task —
//! the lease on `AppState`, the `tokio::spawn`, the body store's process global —
//! stayed in the app.

use std::time::Instant;

use aether_data_contracts::repository::system::{AdminSystemPurgeSummary, AdminSystemPurgeTarget};
use aether_data_contracts::DataLayerError;
use aether_gateway_data::GatewayDataState;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::warn;

use crate::now_unix_secs;

const CLEANUP_RUN_HISTORY_KEY: &str = "admin_cleanup_run_history";
const CLEANUP_RUN_HISTORY_LIMIT: usize = 50;

const CLEANUP_ERROR_INVALID_CONFIGURATION: &str = "invalid_configuration";
const CLEANUP_ERROR_INVALID_INPUT: &str = "invalid_input";
const CLEANUP_ERROR_POSTGRES: &str = "postgres";
const CLEANUP_ERROR_REDIS: &str = "redis";
const CLEANUP_ERROR_SQL: &str = "sql";
pub const CLEANUP_ERROR_TIMED_OUT: &str = "timed_out";
const CLEANUP_ERROR_UNEXPECTED_VALUE: &str = "unexpected_value";
pub const CLEANUP_ERROR_INTERNAL: &str = "internal_error";

pub const USAGE_CLEANUP_KIND: &str = "usage_cleanup";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdminCleanupRunRecord {
    pub id: String,
    pub kind: String,
    pub trigger: String,
    pub status: String,
    pub message: String,
    pub started_at_unix_secs: u64,
    pub completed_at_unix_secs: Option<u64>,
    pub duration_ms: Option<u64>,
    pub summary: Value,
    pub error: Option<String>,
}

pub fn cleanup_data_layer_error_category(error: &DataLayerError) -> &'static str {
    match error {
        DataLayerError::InvalidConfiguration(_) => CLEANUP_ERROR_INVALID_CONFIGURATION,
        DataLayerError::InvalidInput(_) => CLEANUP_ERROR_INVALID_INPUT,
        DataLayerError::Postgres(_) => CLEANUP_ERROR_POSTGRES,
        DataLayerError::Redis(_) => CLEANUP_ERROR_REDIS,
        DataLayerError::Sql(_) => CLEANUP_ERROR_SQL,
        DataLayerError::TimedOut(_) => CLEANUP_ERROR_TIMED_OUT,
        DataLayerError::UnexpectedValue(_) => CLEANUP_ERROR_UNEXPECTED_VALUE,
    }
}

fn normalize_stored_cleanup_error(error: &str) -> &'static str {
    let error = error.trim();
    match error {
        CLEANUP_ERROR_INVALID_CONFIGURATION => CLEANUP_ERROR_INVALID_CONFIGURATION,
        CLEANUP_ERROR_INVALID_INPUT => CLEANUP_ERROR_INVALID_INPUT,
        CLEANUP_ERROR_POSTGRES => CLEANUP_ERROR_POSTGRES,
        CLEANUP_ERROR_REDIS => CLEANUP_ERROR_REDIS,
        CLEANUP_ERROR_SQL => CLEANUP_ERROR_SQL,
        CLEANUP_ERROR_TIMED_OUT => CLEANUP_ERROR_TIMED_OUT,
        CLEANUP_ERROR_UNEXPECTED_VALUE => CLEANUP_ERROR_UNEXPECTED_VALUE,
        CLEANUP_ERROR_INTERNAL => CLEANUP_ERROR_INTERNAL,
        "upstream_unavailable" => "upstream_unavailable",
        "control_unavailable" => "control_unavailable",
        "planning_timed_out" => "planning_timed_out",
        "admission_timed_out" => "admission_timed_out",
        "upstream_error" => "upstream_error",
        "request_rejected" => "request_rejected",
        "plan_usage_limited" => "plan_usage_limited",
        "operation_rejected" => "operation_rejected",
        _ if error.starts_with("invalid configuration:") => CLEANUP_ERROR_INVALID_CONFIGURATION,
        _ if error.starts_with("invalid input:") => CLEANUP_ERROR_INVALID_INPUT,
        _ if error.starts_with("postgres error:") => CLEANUP_ERROR_POSTGRES,
        _ if error.starts_with("redis error:") => CLEANUP_ERROR_REDIS,
        _ if error.starts_with("sql error:") => CLEANUP_ERROR_SQL,
        _ if error.starts_with("operation timed out:") => CLEANUP_ERROR_TIMED_OUT,
        _ if error.starts_with("unexpected database value:") => CLEANUP_ERROR_UNEXPECTED_VALUE,
        _ => CLEANUP_ERROR_INTERNAL,
    }
}

fn normalize_cleanup_run_record(mut record: AdminCleanupRunRecord) -> AdminCleanupRunRecord {
    record.error = record
        .error
        .as_deref()
        .map(normalize_stored_cleanup_error)
        .map(str::to_string);
    record
}

pub async fn list_admin_cleanup_run_records(
    data: &GatewayDataState,
) -> Result<Vec<AdminCleanupRunRecord>, DataLayerError> {
    let Some(value) = data
        .find_system_config_value(CLEANUP_RUN_HISTORY_KEY)
        .await?
    else {
        return Ok(Vec::new());
    };
    Ok(parse_cleanup_run_records(value))
}

pub async fn record_completed_cleanup_run(
    data: &GatewayDataState,
    kind: &str,
    trigger: &str,
    started_at_unix_secs: u64,
    started_at: Instant,
    summary: Value,
    message: impl Into<String>,
) {
    let record = AdminCleanupRunRecord {
        id: uuid::Uuid::new_v4().to_string(),
        kind: kind.to_string(),
        trigger: trigger.to_string(),
        status: "completed".to_string(),
        message: message.into(),
        started_at_unix_secs,
        completed_at_unix_secs: Some(now_unix_secs()),
        duration_ms: Some(
            started_at
                .elapsed()
                .as_millis()
                .try_into()
                .unwrap_or(u64::MAX),
        ),
        summary,
        error: None,
    };
    if let Err(err) = record_admin_cleanup_run(data, record).await {
        warn!(error = %err, kind, "failed to record cleanup run");
    }
}

pub async fn record_failed_cleanup_run(
    data: &GatewayDataState,
    kind: &str,
    trigger: &str,
    started_at_unix_secs: u64,
    started_at: Instant,
    error: &DataLayerError,
) {
    let record = AdminCleanupRunRecord {
        id: uuid::Uuid::new_v4().to_string(),
        kind: kind.to_string(),
        trigger: trigger.to_string(),
        status: "failed".to_string(),
        message: "清理执行失败".to_string(),
        started_at_unix_secs,
        completed_at_unix_secs: Some(now_unix_secs()),
        duration_ms: Some(
            started_at
                .elapsed()
                .as_millis()
                .try_into()
                .unwrap_or(u64::MAX),
        ),
        summary: json!({}),
        error: Some(cleanup_data_layer_error_category(error).to_string()),
    };
    if let Err(err) = record_admin_cleanup_run(data, record).await {
        warn!(error = %err, kind, "failed to record failed cleanup run");
    }
}

pub async fn record_admin_cleanup_run(
    data: &GatewayDataState,
    record: AdminCleanupRunRecord,
) -> Result<(), DataLayerError> {
    let record = normalize_cleanup_run_record(record);
    let mut records = list_admin_cleanup_run_records(data).await?;
    records.retain(|existing| existing.id != record.id);
    records.insert(0, record);
    records.truncate(CLEANUP_RUN_HISTORY_LIMIT);
    let value = serde_json::to_value(records).map_err(|err| {
        DataLayerError::UnexpectedValue(format!("invalid cleanup run history: {err}"))
    })?;
    data.upsert_system_config_entry(
        CLEANUP_RUN_HISTORY_KEY,
        &value,
        Some("最近的系统清理执行记录"),
    )
    .await?;
    Ok(())
}

pub fn parse_cleanup_run_records(value: Value) -> Vec<AdminCleanupRunRecord> {
    value
        .as_array()
        .into_iter()
        .flat_map(|items| items.iter())
        .filter_map(|item| serde_json::from_value::<AdminCleanupRunRecord>(item.clone()).ok())
        .map(normalize_cleanup_run_record)
        .collect()
}

// ---- Task vocabulary ----------------------------------------------------
//
// The record shapes an admin purge writes, and the rule that decides whether a
// `processing` record is a live run or the leftover of a dead process. The
// orchestration that acquires the lease and spawns the purge needs the app (the
// lock is on `AppState`, the body store is a process global) and stayed in the
// binary.

/// Leases cover the run; a purge may take a while but never longer than this, and
/// an expired lease is exactly what makes a crashed run restartable.
pub const CLEANUP_TASK_LOCK_TTL: std::time::Duration = std::time::Duration::from_secs(60 * 60 * 6);
pub const CLEANUP_TASK_LOCK_KEY_PREFIX: &str = "task_runtime:lock:admin.cleanup:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminCleanupTaskKind {
    Config,
    Users,
    RequestBodies,
    Usage,
    AuditLogs,
    Stats,
}

impl AdminCleanupTaskKind {
    pub fn record_kind(self) -> &'static str {
        match self {
            Self::Config => "config_purge",
            Self::Users => "users_purge",
            Self::RequestBodies => "request_bodies",
            Self::Usage => "usage_purge",
            Self::AuditLogs => "audit_logs_purge",
            Self::Stats => "stats_purge",
        }
    }

    pub fn target(self) -> Option<AdminSystemPurgeTarget> {
        match self {
            Self::RequestBodies => None,
            Self::Config => Some(AdminSystemPurgeTarget::Config),
            Self::Users => Some(AdminSystemPurgeTarget::Users),
            Self::Usage => Some(AdminSystemPurgeTarget::Usage),
            Self::AuditLogs => Some(AdminSystemPurgeTarget::AuditLogs),
            Self::Stats => Some(AdminSystemPurgeTarget::Stats),
        }
    }

    pub fn start_message(self) -> String {
        match self {
            Self::Config => "系统配置后台清空已开始".to_string(),
            Self::Users => "非管理员用户后台清空已开始".to_string(),
            Self::RequestBodies => "请求/响应体后台清理已开始".to_string(),
            Self::Usage => "使用记录后台清空已开始".to_string(),
            Self::AuditLogs => "审计日志后台清空已开始".to_string(),
            Self::Stats => "统计聚合后台清空和重建已开始".to_string(),
        }
    }

    pub fn failure_message(self) -> &'static str {
        match self {
            Self::Config => "系统配置后台清空失败",
            Self::Users => "非管理员用户后台清空失败",
            Self::RequestBodies => "请求/响应体后台清理失败",
            Self::Usage => "使用记录后台清空失败",
            Self::AuditLogs => "审计日志后台清空失败",
            Self::Stats => "统计聚合后台清空或重建失败",
        }
    }
}

/// The purge names as the admin system surface spells them, mapped to the kinds
/// a cleanup-run record uses. The impl lives here rather than in the binary
/// because both enums are defined outside it.
impl From<aether_domain_system::host::SystemPurgeTaskKind> for AdminCleanupTaskKind {
    fn from(kind: aether_domain_system::host::SystemPurgeTaskKind) -> Self {
        match kind {
            aether_domain_system::host::SystemPurgeTaskKind::Config => Self::Config,
            aether_domain_system::host::SystemPurgeTaskKind::Users => Self::Users,
            aether_domain_system::host::SystemPurgeTaskKind::RequestBodies => Self::RequestBodies,
            aether_domain_system::host::SystemPurgeTaskKind::Usage => Self::Usage,
            aether_domain_system::host::SystemPurgeTaskKind::AuditLogs => Self::AuditLogs,
            aether_domain_system::host::SystemPurgeTaskKind::Stats => Self::Stats,
        }
    }
}

pub fn cleanup_task_lock_key(kind: AdminCleanupTaskKind) -> String {
    format!("{CLEANUP_TASK_LOCK_KEY_PREFIX}{}", kind.record_kind())
}

pub fn initial_task_summary(kind: AdminCleanupTaskKind) -> Value {
    match kind {
        AdminCleanupTaskKind::RequestBodies => json!({
            "cleaned": {},
            "total": 0,
        }),
        AdminCleanupTaskKind::Stats => json!({
            "deleted": {},
            "rebuilt": {},
        }),
        AdminCleanupTaskKind::Config
        | AdminCleanupTaskKind::Users
        | AdminCleanupTaskKind::Usage
        | AdminCleanupTaskKind::AuditLogs => json!({
            "deleted": {},
        }),
    }
}

pub fn cleanup_task_record(
    initial: &AdminCleanupRunRecord,
    status: &str,
    message: String,
    summary: Value,
    started_at: Option<Instant>,
    error: Option<String>,
) -> AdminCleanupRunRecord {
    let completed = matches!(status, "completed" | "failed");
    AdminCleanupRunRecord {
        id: initial.id.clone(),
        kind: initial.kind.clone(),
        trigger: initial.trigger.clone(),
        status: status.to_string(),
        message,
        started_at_unix_secs: initial.started_at_unix_secs,
        completed_at_unix_secs: completed.then(now_unix_secs),
        duration_ms: started_at
            .map(|value| value.elapsed().as_millis().try_into().unwrap_or(u64::MAX)),
        summary,
        error,
    }
}

pub fn request_body_cleanup_record(
    initial: &AdminCleanupRunRecord,
    status: &str,
    message: String,
    total: &AdminSystemPurgeSummary,
    started_at: Option<Instant>,
    error: Option<String>,
) -> AdminCleanupRunRecord {
    let completed = matches!(status, "completed" | "failed");
    AdminCleanupRunRecord {
        id: initial.id.clone(),
        kind: initial.kind.clone(),
        trigger: initial.trigger.clone(),
        status: status.to_string(),
        message,
        started_at_unix_secs: initial.started_at_unix_secs,
        completed_at_unix_secs: completed.then(now_unix_secs),
        duration_ms: started_at
            .map(|value| value.elapsed().as_millis().try_into().unwrap_or(u64::MAX)),
        summary: json!({
            "cleaned": total.affected,
            "total": total.total(),
        }),
        error,
    }
}

pub fn cleanup_run_is_stale_processing(
    record: &AdminCleanupRunRecord,
    kind: AdminCleanupTaskKind,
    now_unix_secs: u64,
    ttl_secs: u64,
) -> bool {
    record.kind == kind.record_kind()
        && record.status == "processing"
        && now_unix_secs.saturating_sub(record.started_at_unix_secs) >= ttl_secs
}

/// Rewrites leftovers of a crashed run.
///
/// A process killed mid-run leaves its record at `processing` forever: the admin
/// UI shows a task that never finishes, and it is indistinguishable from one that
/// is genuinely running. Getting the lease proves nobody holds the run any more,
/// so any `processing` record older than the lease TTL is dead.
pub async fn mark_stale_cleanup_runs(data: &GatewayDataState, kind: AdminCleanupTaskKind) {
    let Ok(records) = list_admin_cleanup_run_records(data).await else {
        return;
    };
    let now = now_unix_secs();
    let ttl_secs = CLEANUP_TASK_LOCK_TTL.as_secs();
    for mut record in records {
        if !cleanup_run_is_stale_processing(&record, kind, now, ttl_secs) {
            continue;
        }
        record.status = "failed".to_string();
        record.message = "上一次清理任务未正常结束（进程退出或超时），已标记为失败".to_string();
        record.completed_at_unix_secs = Some(now);
        record.error = Some(CLEANUP_ERROR_TIMED_OUT.to_string());
        if let Err(err) = record_admin_cleanup_run(data, record).await {
            warn!(error = %err, "failed to mark stale cleanup run as failed");
        }
    }
}
