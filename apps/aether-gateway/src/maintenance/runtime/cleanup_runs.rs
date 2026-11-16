use std::time::Instant;

use aether_data_contracts::repository::system::{AdminSystemPurgeSummary, AdminSystemPurgeTarget};
use aether_gateway_maintenance_core::{
    cleanup_data_layer_error_category, list_admin_cleanup_run_records, now_unix_secs,
    rebuild_admin_stats_once, record_admin_cleanup_run, AdminCleanupRunRecord,
    CLEANUP_ERROR_INTERNAL, CLEANUP_ERROR_TIMED_OUT,
};
use aether_runtime_state::RuntimeLockLease;
use axum::http::StatusCode;
use serde_json::{json, Value};
use std::time::Duration;
use tracing::{info, warn};

use crate::data::GatewayDataState;
use crate::{AppState, GatewayError};

/// Leases cover the run; a purge may take a while but never longer than this, and
/// an expired lease is exactly what makes a crashed run restartable.
const CLEANUP_TASK_LOCK_TTL: Duration = Duration::from_secs(60 * 60 * 6);
const CLEANUP_TASK_LOCK_KEY_PREFIX: &str = "task_runtime:lock:admin.cleanup:";

fn cleanup_gateway_error_category(error: &GatewayError) -> &'static str {
    match error {
        GatewayError::UpstreamUnavailable { .. } => "upstream_unavailable",
        GatewayError::ControlUnavailable { .. } => "control_unavailable",
        GatewayError::LocalExecutionPlanningTimeout { .. } => "planning_timed_out",
        GatewayError::AdmissionTimeout { .. } => "admission_timed_out",
        GatewayError::Client { status, .. } if status.is_server_error() => "upstream_error",
        GatewayError::Client { .. } => "request_rejected",
        GatewayError::PlanUsageLimited(_) => "plan_usage_limited",
        GatewayError::LastActiveAdminUpdateDenied | GatewayError::LastActiveAdminDeleteDenied => {
            "operation_rejected"
        }
        GatewayError::Internal(_) => CLEANUP_ERROR_INTERNAL,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdminCleanupTaskKind {
    Config,
    Users,
    RequestBodies,
    Usage,
    AuditLogs,
    Stats,
}

impl AdminCleanupTaskKind {
    fn record_kind(self) -> &'static str {
        match self {
            Self::Config => "config_purge",
            Self::Users => "users_purge",
            Self::RequestBodies => "request_bodies",
            Self::Usage => "usage_purge",
            Self::AuditLogs => "audit_logs_purge",
            Self::Stats => "stats_purge",
        }
    }

    fn target(self) -> Option<AdminSystemPurgeTarget> {
        match self {
            Self::RequestBodies => None,
            Self::Config => Some(AdminSystemPurgeTarget::Config),
            Self::Users => Some(AdminSystemPurgeTarget::Users),
            Self::Usage => Some(AdminSystemPurgeTarget::Usage),
            Self::AuditLogs => Some(AdminSystemPurgeTarget::AuditLogs),
            Self::Stats => Some(AdminSystemPurgeTarget::Stats),
        }
    }

    fn start_message(self) -> String {
        match self {
            Self::Config => "系统配置后台清空已开始".to_string(),
            Self::Users => "非管理员用户后台清空已开始".to_string(),
            Self::RequestBodies => "请求/响应体后台清理已开始".to_string(),
            Self::Usage => "使用记录后台清空已开始".to_string(),
            Self::AuditLogs => "审计日志后台清空已开始".to_string(),
            Self::Stats => "统计聚合后台清空和重建已开始".to_string(),
        }
    }

    fn failure_message(self) -> &'static str {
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

fn cleanup_task_lock_key(kind: AdminCleanupTaskKind) -> String {
    format!("{CLEANUP_TASK_LOCK_KEY_PREFIX}{}", kind.record_kind())
}

pub(crate) async fn start_admin_system_purge_task(
    app: AppState,
    kind: AdminCleanupTaskKind,
) -> Result<AdminCleanupRunRecord, GatewayError> {
    let data = app.data.clone();
    let records = list_admin_cleanup_run_records(&data)
        .await
        .map_err(|err| GatewayError::Internal(err.to_string()))?;
    // Only a *live* run blocks a new one. A process killed mid-run used to leave a
    // `processing` record behind that denied every later run forever (until
    // someone edited the database), and a genuinely dead run would keep reporting
    // "processing" in the admin UI. The lease below tells the two apart.
    let lock_key = cleanup_task_lock_key(kind);
    let lock = match app
        .runtime_state
        .lock_try_acquire(&lock_key, app.local_instance_id(), CLEANUP_TASK_LOCK_TTL)
        .await
    {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            // Another node (or a previous invocation whose lease is still alive)
            // owns the run: report it instead of starting a competing one.
            let existing = records
                .iter()
                .find(|record| record.kind == kind.record_kind() && record.status == "processing")
                .cloned();
            return match existing {
                Some(existing) => Ok(existing),
                None => Err(GatewayError::Client {
                    status: StatusCode::CONFLICT,
                    message: "该清理任务正在其它节点执行，请稍后重试".to_string(),
                }),
            };
        }
        Err(_) => {
            warn!(
                error_category = "lock_acquisition_failed",
                "cleanup task lock acquisition failed"
            );
            return Err(GatewayError::Client {
                status: StatusCode::SERVICE_UNAVAILABLE,
                message: "无法获取清理任务锁，请稍后重试".to_string(),
            });
        }
    };

    mark_stale_cleanup_runs(&data, kind).await;

    let started_at = now_unix_secs();
    let record = AdminCleanupRunRecord {
        id: uuid::Uuid::new_v4().to_string(),
        kind: kind.record_kind().to_string(),
        trigger: "manual".to_string(),
        status: "processing".to_string(),
        message: kind.start_message(),
        started_at_unix_secs: started_at,
        completed_at_unix_secs: None,
        duration_ms: None,
        summary: initial_task_summary(kind),
        error: None,
    };
    record_admin_cleanup_run(&data, record.clone())
        .await
        .map_err(|err| GatewayError::Internal(err.to_string()))?;

    match kind {
        AdminCleanupTaskKind::RequestBodies => {
            tokio::spawn(run_request_body_cleanup_task(app, record.clone(), lock));
        }
        AdminCleanupTaskKind::Usage
        | AdminCleanupTaskKind::AuditLogs
        | AdminCleanupTaskKind::Config
        | AdminCleanupTaskKind::Users
        | AdminCleanupTaskKind::Stats => {
            tokio::spawn(run_admin_system_purge_task(app, record.clone(), kind, lock));
        }
    }
    Ok(record)
}

async fn run_request_body_cleanup_task(
    app: AppState,
    initial_record: AdminCleanupRunRecord,
    lock: RuntimeLockLease,
) {
    let data = app.data.clone();
    let started_at = Instant::now();

    // Purge files before the table so a body written while the task runs cannot
    // lose its file after its row is already gone.
    if let Some(store) = aether_body_store::global() {
        if let Err(err) = store.purge_all().await {
            warn!(error = %err, "request body file purge failed");
        }
    }

    match data.purge_admin_request_bodies_all().await {
        Ok(total) => {
            let completed = request_body_cleanup_record(
                &initial_record,
                "completed",
                format!("请求/响应体后台清理完成，影响 {} 行", total.total()),
                &total,
                Some(started_at),
                None,
            );
            if let Err(err) = record_admin_cleanup_run(&data, completed).await {
                warn!(error = %err, "failed to record request body cleanup completion");
            }
            info!(
                event_name = "request_body_cleanup_task_completed",
                log_type = "ops",
                worker = "request_body_cleanup_task",
                affected = total.total(),
                "gateway finished request body cleanup task"
            );
        }
        Err(err) => {
            let failed = request_body_cleanup_record(
                &initial_record,
                "failed",
                "请求/响应体后台清理失败".to_string(),
                &AdminSystemPurgeSummary::default(),
                Some(started_at),
                Some(cleanup_data_layer_error_category(&err).to_string()),
            );
            if let Err(record_err) = record_admin_cleanup_run(&data, failed).await {
                warn!(error = %record_err, "failed to record request body cleanup failure");
            }
            warn!(error = %err, "request body cleanup task failed");
        }
    }
    let _ = app.runtime_state.lock_release(&lock).await;
}

async fn run_admin_system_purge_task(
    app: AppState,
    initial_record: AdminCleanupRunRecord,
    kind: AdminCleanupTaskKind,
    lock: RuntimeLockLease,
) {
    let started_at = Instant::now();
    let data = app.data.clone();
    match run_admin_system_purge_task_once(&app, kind).await {
        Ok((summary, message)) => {
            let completed = cleanup_task_record(
                &initial_record,
                "completed",
                message,
                summary,
                Some(started_at),
                None,
            );
            if let Err(err) = record_admin_cleanup_run(&data, completed).await {
                warn!(error = %err, "failed to record admin system purge task completion");
            }
            info!(
                event_name = "admin_system_purge_task_completed",
                log_type = "ops",
                worker = "admin_system_purge_task",
                kind = ?kind,
                "gateway finished admin system purge task"
            );
        }
        Err(err) => {
            let failed = cleanup_task_record(
                &initial_record,
                "failed",
                kind.failure_message().to_string(),
                json!({}),
                Some(started_at),
                Some(cleanup_gateway_error_category(&err).to_string()),
            );
            if let Err(record_err) = record_admin_cleanup_run(&data, failed).await {
                warn!(error = %record_err, "failed to record admin system purge task failure");
            }
            warn!(error = %crate::error::redact_error_debug(&err), kind = ?kind, "admin system purge task failed");
        }
    }
    let _ = app.runtime_state.lock_release(&lock).await;
}

async fn run_admin_system_purge_task_once(
    app: &AppState,
    kind: AdminCleanupTaskKind,
) -> Result<(Value, String), GatewayError> {
    let target = kind
        .target()
        .expect("non-request-body cleanup task should map to purge target");
    let purge = app.purge_admin_system_data(target).await?;
    let deleted_total = purge.total();
    let affected = purge.affected.clone();

    if kind == AdminCleanupTaskKind::Stats {
        let rebuild = rebuild_admin_stats_once(&app.data)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))?;
        let message = if rebuild.capped {
            format!(
                "统计聚合后台清空完成，已重建 {} 个小时桶和 {} 个日桶，仍有历史统计待后台任务继续重建",
                rebuild.hourly_buckets, rebuild.daily_buckets
            )
        } else {
            format!(
                "统计聚合后台清空并重建完成，删除 {} 行，重建 {} 个小时桶和 {} 个日桶",
                deleted_total, rebuild.hourly_buckets, rebuild.daily_buckets
            )
        };
        return Ok((
            json!({
                "deleted": affected,
                "rebuilt": {
                    "hourly_buckets": rebuild.hourly_buckets,
                    "daily_buckets": rebuild.daily_buckets,
                    "capped": rebuild.capped,
                },
                "total": deleted_total,
            }),
            message,
        ));
    }

    let message = match kind {
        AdminCleanupTaskKind::Config => format!("系统配置后台清空完成，影响 {deleted_total} 行"),
        AdminCleanupTaskKind::Users => format!("非管理员用户后台清空完成，影响 {deleted_total} 行"),
        AdminCleanupTaskKind::Usage => format!("使用记录后台清空完成，影响 {deleted_total} 行"),
        AdminCleanupTaskKind::AuditLogs => format!("审计日志后台清空完成，影响 {deleted_total} 行"),
        AdminCleanupTaskKind::RequestBodies | AdminCleanupTaskKind::Stats => unreachable!(),
    };
    Ok((
        json!({
            "deleted": affected,
            "total": deleted_total,
        }),
        message,
    ))
}

fn initial_task_summary(kind: AdminCleanupTaskKind) -> Value {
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

fn cleanup_task_record(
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

fn request_body_cleanup_record(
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

fn cleanup_run_is_stale_processing(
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
async fn mark_stale_cleanup_runs(data: &GatewayDataState, kind: AdminCleanupTaskKind) {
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

#[cfg(test)]
mod tests {
    use aether_data_contracts::DataLayerError;
    use aether_gateway_maintenance_core::{
        cleanup_data_layer_error_category, parse_cleanup_run_records, AdminCleanupRunRecord,
    };
    use serde_json::json;

    use super::{cleanup_run_is_stale_processing, cleanup_task_lock_key, AdminCleanupTaskKind};

    #[test]
    fn cleanup_error_categories_do_not_include_data_layer_details() {
        let error = DataLayerError::Postgres(
            "connection failed for postgresql://admin:database-secret@db.internal/aether"
                .to_string(),
        );

        assert_eq!(cleanup_data_layer_error_category(&error), "postgres");
        assert!(!cleanup_data_layer_error_category(&error).contains("database-secret"));
    }

    fn processing_record(kind: &str, started_at_unix_secs: u64) -> AdminCleanupRunRecord {
        AdminCleanupRunRecord {
            id: "run".to_string(),
            kind: kind.to_string(),
            trigger: "manual".to_string(),
            status: "processing".to_string(),
            message: "清理中".to_string(),
            started_at_unix_secs,
            completed_at_unix_secs: None,
            duration_ms: None,
            summary: json!({}),
            error: None,
        }
    }

    #[test]
    fn stale_processing_run_is_only_reaped_after_the_lease_ttl() {
        let kind = AdminCleanupTaskKind::Usage;
        let ttl_secs = 6 * 60 * 60;

        // Still inside the lease: a genuinely running task must not be declared dead.
        let live = processing_record(kind.record_kind(), 1_000);
        assert!(!cleanup_run_is_stale_processing(
            &live,
            kind,
            1_000 + ttl_secs - 1,
            ttl_secs,
        ));

        assert!(cleanup_run_is_stale_processing(
            &live,
            kind,
            1_000 + ttl_secs,
            ttl_secs,
        ));

        // Different kind: reaping another task's record would corrupt its history.
        let other = processing_record("audit_logs_cleanup", 1_000);
        assert!(!cleanup_run_is_stale_processing(
            &other,
            kind,
            1_000 + ttl_secs * 4,
            ttl_secs,
        ));

        let mut finished = live.clone();
        finished.status = "completed".to_string();
        assert!(!cleanup_run_is_stale_processing(
            &finished,
            kind,
            1_000 + ttl_secs * 4,
            ttl_secs,
        ));
    }

    #[test]
    fn cleanup_task_lock_keys_are_per_kind() {
        assert_ne!(
            cleanup_task_lock_key(AdminCleanupTaskKind::Usage),
            cleanup_task_lock_key(AdminCleanupTaskKind::AuditLogs)
        );
    }

    #[test]
    fn cleanup_history_read_projection_removes_legacy_error_details() {
        let secret = "postgres error: password=database-secret path=/srv/aether/private.db";
        let stored = AdminCleanupRunRecord {
            id: "cleanup-secret-regression".to_string(),
            kind: "usage_cleanup".to_string(),
            trigger: "manual".to_string(),
            status: "failed".to_string(),
            message: "请求记录手动清理失败".to_string(),
            started_at_unix_secs: 1,
            completed_at_unix_secs: Some(2),
            duration_ms: Some(10),
            summary: json!({}),
            error: Some(secret.to_string()),
        };

        let records = parse_cleanup_run_records(json!([stored]));
        let serialized = serde_json::to_string(&records).expect("cleanup records should serialize");

        assert_eq!(records[0].error.as_deref(), Some("postgres"));
        assert!(!serialized.contains("database-secret"));
        assert!(!serialized.contains("/srv/aether/private.db"));
    }
}
