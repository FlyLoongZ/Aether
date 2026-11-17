//! Every task this service registers: its key, its kind, its retry policy, and the
//! state snapshot one of them mirrors.
//!
//! The keys are the contract between an admin API, a worker, and the run rows
//! in storage — they are stored as text in `background_tasks`, so renaming one
//! is a data migration, not a refactor.
//!
//! Nothing here touches the clock, the database, or a host type: this is the
//! part of the task runtime that is pure data, which is why it can live in a
//! shared crate while the workers that honour it stay in the application.

use aether_data_contracts::repository::background_tasks::BackgroundTaskKind;
use aether_task_core::{RetryPolicy, TaskDefinition, TaskKind};

pub const TASK_KEY_PROVIDER_DELETE: &str = "admin.provider.delete";
pub const TASK_KEY_PROVIDER_OAUTH_BATCH_IMPORT: &str = "admin.provider.oauth.batch_import";
pub const TASK_KEY_SYSTEM_S3_BACKUP: &str = "system.s3.backup";
pub const TASK_KEY_SYSTEM_S3_BACKUP_WORKER: &str = "system.s3.backup.worker";
pub const TASK_KEY_USAGE_QUEUE_WORKER: &str = "usage.queue.worker";
pub const TASK_KEY_USAGE_COUNTER_FLUSH: &str = "usage.counter.flush.worker";
pub const TASK_KEY_MODEL_FETCH_WORKER: &str = "model.fetch.worker";
pub const TASK_KEY_CODEX_CLIENT_PROFILE: &str = "maintenance.codex.client.profile";
pub const TASK_KEY_CLAUDE_CODE_CLIENT_PROFILE: &str = "maintenance.claude_code.client.profile";
pub const TASK_KEY_XAI_CLIENT_PROFILE: &str = "maintenance.xai.client.profile";
pub const TASK_KEY_PROVIDER_QUOTA_RESET: &str = "provider.quota.reset.worker";
pub const TASK_KEY_ACCOUNT_SELF_CHECK: &str = "account.self_check.worker";
pub const TASK_KEY_POOL_SCORE_REBUILD: &str = "pool.score.rebuild.worker";
pub const TASK_KEY_POOL_QUOTA_PROBE: &str = "pool.quota.probe.worker";
pub const TASK_KEY_POOL_MONITOR: &str = "pool.monitor.worker";
pub const TASK_KEY_AUDIT_CLEANUP: &str = "maintenance.audit.cleanup";
pub const TASK_KEY_DB_MAINTENANCE: &str = "maintenance.database";
pub const TASK_KEY_PENDING_CLEANUP: &str = "maintenance.pending.cleanup";
pub const TASK_KEY_REQUEST_CANDIDATE_CLEANUP: &str = "maintenance.request.candidate.cleanup";
pub const TASK_KEY_GEMINI_FILES_CLEANUP: &str = "maintenance.gemini.files.cleanup";
pub const TASK_KEY_FIXED_PROVIDER_RECONCILIATION: &str =
    "maintenance.provider.fixed_template.reconcile";
pub const TASK_KEY_OAUTH_TOKEN_REFRESH: &str = "maintenance.oauth.token.refresh";
pub const TASK_KEY_PROVIDER_CHECKIN: &str = "maintenance.provider.checkin";
pub const TASK_KEY_PROVIDER_QUOTA_ALERT: &str = "maintenance.provider.quota_alert";
pub const TASK_KEY_USAGE_CLEANUP: &str = "maintenance.usage.cleanup";
pub const TASK_KEY_WALLET_DAILY_USAGE_AGG: &str = "maintenance.wallet.daily.usage.agg";
pub const TASK_KEY_STATS_DAILY_AGG: &str = "maintenance.stats.daily.agg";
pub const TASK_KEY_STATS_HOURLY_AGG: &str = "maintenance.stats.hourly.agg";
pub const TASK_KEY_USAGE_SYNC_REPORT: &str = "usage.sync.report";
pub const TASK_KEY_PROVIDER_OAUTH_ACCOUNT_REFRESH: &str = "provider.oauth.account.refresh";
pub const TASK_KEY_PROVIDER_BALANCE_REFRESH: &str = "provider.ops.balance.refresh";

const RETRY_ONCE: RetryPolicy = RetryPolicy { max_attempts: 1 };
const RETRY_THREE: RetryPolicy = RetryPolicy { max_attempts: 3 };

const TASK_DEFINITIONS: &[TaskDefinition] = &[
    TaskDefinition::new(
        TASK_KEY_PROVIDER_DELETE,
        TaskKind::OnDemand,
        "manual",
        false,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_PROVIDER_OAUTH_BATCH_IMPORT,
        TaskKind::OnDemand,
        "manual",
        false,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_SYSTEM_S3_BACKUP,
        TaskKind::Scheduled,
        "manual",
        false,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_SYSTEM_S3_BACKUP_WORKER,
        TaskKind::Daemon,
        "daemon",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_USAGE_QUEUE_WORKER,
        TaskKind::Daemon,
        "daemon",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_USAGE_COUNTER_FLUSH,
        TaskKind::Daemon,
        "daemon",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_MODEL_FETCH_WORKER,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_CODEX_CLIENT_PROFILE,
        TaskKind::Scheduled,
        "daily",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_CLAUDE_CODE_CLIENT_PROFILE,
        TaskKind::Scheduled,
        "daily",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_XAI_CLIENT_PROFILE,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_PROVIDER_QUOTA_RESET,
        TaskKind::Scheduled,
        "daily",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_ACCOUNT_SELF_CHECK,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_POOL_SCORE_REBUILD,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_POOL_QUOTA_PROBE,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_POOL_MONITOR,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_AUDIT_CLEANUP,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_DB_MAINTENANCE,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_PENDING_CLEANUP,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_REQUEST_CANDIDATE_CLEANUP,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_GEMINI_FILES_CLEANUP,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_FIXED_PROVIDER_RECONCILIATION,
        TaskKind::FireAndForget,
        "startup",
        true,
        false,
        RETRY_THREE,
    ),
    TaskDefinition::new(
        TASK_KEY_OAUTH_TOKEN_REFRESH,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_PROVIDER_CHECKIN,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_PROVIDER_QUOTA_ALERT,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_USAGE_CLEANUP,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_WALLET_DAILY_USAGE_AGG,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_STATS_DAILY_AGG,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_STATS_HOURLY_AGG,
        TaskKind::Scheduled,
        "interval",
        true,
        true,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_USAGE_SYNC_REPORT,
        TaskKind::FireAndForget,
        "internal",
        false,
        false,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_PROVIDER_OAUTH_ACCOUNT_REFRESH,
        TaskKind::FireAndForget,
        "internal",
        false,
        false,
        RETRY_ONCE,
    ),
    TaskDefinition::new(
        TASK_KEY_PROVIDER_BALANCE_REFRESH,
        TaskKind::FireAndForget,
        "internal",
        false,
        false,
        RETRY_ONCE,
    ),
];

pub fn task_definitions() -> &'static [TaskDefinition] {
    TASK_DEFINITIONS
}

pub fn task_definition(task_key: &str) -> Option<TaskDefinition> {
    task_definitions()
        .iter()
        .copied()
        .find(|definition| definition.key == task_key)
}

pub const fn background_task_kind(kind: TaskKind) -> BackgroundTaskKind {
    match kind {
        TaskKind::Scheduled => BackgroundTaskKind::Scheduled,
        TaskKind::Daemon => BackgroundTaskKind::Daemon,
        TaskKind::OnDemand => BackgroundTaskKind::OnDemand,
        TaskKind::FireAndForget => BackgroundTaskKind::FireAndForget,
    }
}

/// 一个 provider 删除任务（`TASK_KEY_PROVIDER_DELETE`）的状态镜像：后台运行器、
/// 管理端读取路径与宿主进程读写的是同一份字段。
///
/// 字段名同时是 `background_tasks` 运行记录 `result_json` 的键名，且管理端按 `status`
/// 的字面值决定是否写终态审计；两处都不经过枚举解析，所以字段与 `status` 的字符串
/// 值都必须逐字保留，改名即等于让已存任务读不出来。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProviderDeleteTaskState {
    pub task_id: String,
    pub provider_id: String,
    pub status: String,
    pub stage: String,
    pub total_keys: usize,
    pub deleted_keys: usize,
    pub total_endpoints: usize,
    pub deleted_endpoints: usize,
    pub message: String,
}

impl ProviderDeleteTaskState {
    /// 只有已排队与执行中属于进行中，其余状态一律按终态处理。
    pub fn is_active(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "running")
    }
}

#[cfg(test)]
mod provider_delete_task_state_tests {
    use super::ProviderDeleteTaskState;

    fn task_with_status(status: &str) -> ProviderDeleteTaskState {
        ProviderDeleteTaskState {
            task_id: "task-1".to_string(),
            provider_id: "provider-1".to_string(),
            status: status.to_string(),
            stage: "deleting".to_string(),
            total_keys: 3,
            deleted_keys: 1,
            total_endpoints: 2,
            deleted_endpoints: 1,
            message: "deleting keys".to_string(),
        }
    }

    #[test]
    fn only_queued_and_running_statuses_are_active() {
        for status in ["pending", "running"] {
            assert!(
                task_with_status(status).is_active(),
                "{status} must be active"
            );
        }
        for status in ["completed", "failed"] {
            assert!(
                !task_with_status(status).is_active(),
                "{status} must be terminal"
            );
        }
    }

    #[test]
    fn serde_round_trip_keeps_every_field() {
        let original = task_with_status("running");
        let value = serde_json::to_value(&original).expect("task state should serialize");
        assert_eq!(
            value,
            serde_json::json!({
                "task_id": "task-1",
                "provider_id": "provider-1",
                "status": "running",
                "stage": "deleting",
                "total_keys": 3,
                "deleted_keys": 1,
                "total_endpoints": 2,
                "deleted_endpoints": 1,
                "message": "deleting keys",
            }),
            "every field must keep its name on the wire"
        );
        let decoded: ProviderDeleteTaskState =
            serde_json::from_value(value).expect("task state should deserialize");
        assert_eq!(decoded, original);
    }
}

#[cfg(test)]
mod client_profile_task_tests {
    use super::*;

    #[test]
    fn removed_proxy_workers_are_not_registered() {
        for key in [
            "maintenance.proxy.node.stale.cleanup",
            "maintenance.proxy.node.metrics.cleanup",
            "maintenance.proxy.upgrade.rollout",
        ] {
            assert!(
                task_definition(key).is_none(),
                "removed worker {key} must stay unregistered"
            );
        }
    }

    #[test]
    fn all_cli_client_profile_tasks_are_registered_once() {
        for (key, trigger) in [
            (TASK_KEY_CODEX_CLIENT_PROFILE, "daily"),
            (TASK_KEY_CLAUDE_CODE_CLIENT_PROFILE, "daily"),
            (TASK_KEY_XAI_CLIENT_PROFILE, "interval"),
        ] {
            let definitions: Vec<_> = task_definitions()
                .iter()
                .filter(|definition| definition.key == key)
                .collect();
            assert_eq!(definitions.len(), 1, "task {key} must be registered once");
            let definition = definitions[0];
            assert_eq!(definition.kind, TaskKind::Scheduled);
            assert_eq!(definition.trigger, trigger);
            assert!(definition.singleton);
            assert!(definition.persist_history);
        }
    }
}
