//! The composition root for background workers.
//!
//! Every `spawn_*_worker` the process runs is wired here, in one place, so that
//! `state/` does not have to name `maintenance::*`. While this method lived on
//! `impl AppState` inside `state/core.rs`, `state` imported `maintenance` and
//! `maintenance` imported `AppState` — one of the real cycles in this tree. The
//! method is still `impl AppState` (Rust allows the split); only the file moved.

use crate::cli_client_profile::spawn_worker as spawn_cli_client_profile_worker;
use crate::maintenance::{
    spawn_account_self_check_worker, spawn_audit_cleanup_worker, spawn_db_maintenance_worker,
    spawn_fixed_provider_reconciliation_task, spawn_gemini_file_mapping_cleanup_worker,
    spawn_oauth_token_refresh_worker, spawn_pending_cleanup_worker, spawn_pool_monitor_worker,
    spawn_pool_quota_probe_worker, spawn_pool_score_rebuild_worker, spawn_provider_checkin_worker,
    spawn_provider_quota_alert_worker, spawn_request_candidate_cleanup_worker,
    spawn_stats_aggregation_worker, spawn_stats_hourly_aggregation_worker,
    spawn_usage_cleanup_worker, spawn_usage_counter_flush_worker,
    spawn_wallet_daily_usage_aggregation_worker,
};
use crate::model_fetch::spawn_model_fetch_worker;
use crate::state::AppState;
use aether_client_profile::CLI_PROFILES;

impl AppState {
    pub fn spawn_background_tasks(&self) -> aether_task_runtime::TaskSupervisor {
        let background_state = self.background_worker_state();
        let mut supervisor =
            aether_task_runtime::TaskSupervisor::with_metrics(self.task_supervisor_metrics.clone());
        let record_boot = |task_key: &'static str| {
            if !background_state.has_background_task_data_writer() {
                return;
            }
            let Some(definition) = aether_task_runtime::registry::task_definition(task_key) else {
                return;
            };
            std::mem::drop(aether_task_runtime::spawn_record_worker_boot(
                background_state.clone(),
                task_key,
                aether_task_runtime::registry::background_task_kind(definition.kind),
                definition.trigger,
            ));
        };

        if let Some(handle) = self
            .usage_runtime
            .spawn_worker_supervisor(background_state.data.clone())
        {
            supervisor.supervise_handle(
                aether_task_runtime::registry::TASK_KEY_USAGE_QUEUE_WORKER,
                handle,
            );
            record_boot(aether_task_runtime::registry::TASK_KEY_USAGE_QUEUE_WORKER);
        }

        if let Some(handle) = spawn_fixed_provider_reconciliation_task(background_state.clone()) {
            // This is a bounded startup reconciliation, not a long-running worker. Dropping a
            // Tokio JoinHandle detaches it; supervising it as a worker would incorrectly count
            // its successful completion as an unexpected background-task exit.
            std::mem::drop(handle);
        }

        let mut supervise_worker =
            |task_key: &'static str, handle: Option<tokio::task::JoinHandle<()>>| {
                if let Some(handle) = handle {
                    supervisor.supervise_handle(task_key, handle);
                    record_boot(task_key);
                }
            };

        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_USAGE_COUNTER_FLUSH,
            spawn_usage_counter_flush_worker(
                background_state.clone(),
                self.usage_counter_flush_metrics.clone(),
            ),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_PROVIDER_QUOTA_RESET,
            crate::wallet_runtime::spawn_provider_quota_reset_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_AUDIT_CLEANUP,
            spawn_audit_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_DB_MAINTENANCE,
            spawn_db_maintenance_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_WALLET_DAILY_USAGE_AGG,
            spawn_wallet_daily_usage_aggregation_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_STATS_DAILY_AGG,
            spawn_stats_aggregation_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_USAGE_CLEANUP,
            spawn_usage_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_POOL_MONITOR,
            spawn_pool_monitor_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_ACCOUNT_SELF_CHECK,
            spawn_account_self_check_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_POOL_SCORE_REBUILD,
            spawn_pool_score_rebuild_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_POOL_QUOTA_PROBE,
            spawn_pool_quota_probe_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_STATS_HOURLY_AGG,
            spawn_stats_hourly_aggregation_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_PENDING_CLEANUP,
            spawn_pending_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_PROVIDER_CHECKIN,
            spawn_provider_checkin_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_PROVIDER_QUOTA_ALERT,
            spawn_provider_quota_alert_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_OAUTH_TOKEN_REFRESH,
            spawn_oauth_token_refresh_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_REQUEST_CANDIDATE_CLEANUP,
            spawn_request_candidate_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_GEMINI_FILES_CLEANUP,
            spawn_gemini_file_mapping_cleanup_worker(background_state.clone()),
        );
        supervise_worker(
            aether_task_runtime::registry::TASK_KEY_MODEL_FETCH_WORKER,
            spawn_model_fetch_worker(background_state.clone()),
        );
        for spec in CLI_PROFILES {
            supervise_worker(
                spec.task_key(),
                Some(spawn_cli_client_profile_worker(
                    spec,
                    background_state.clone(),
                )),
            );
        }
        supervise_worker(
            aether_gateway_backup::worker::S3_BACKUP_WORKER_TASK_KEY,
            crate::backup::worker::spawn_s3_backup_worker(background_state.clone()),
        );

        supervisor
    }
}
