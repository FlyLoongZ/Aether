//! Gateway maintenance logic that never touches `AppState`.
//!
//! Everything here only needs a [`GatewayDataState`]: retention sweeps, the
//! aggregation targets every worker schedules against, the system-config knobs
//! they read, and the cleanup-run history they write. The worker/lock/`AppState`
//! half stayed in `apps/aether-gateway/src/maintenance`.
//!
//! The module split mirrors the previous in-app `maintenance/runtime/` layout so
//! the code is recognisable, and the constants plus the free functions below
//! mirror what used to sit in `maintenance/runtime.rs`.

pub mod account_self_check;
pub mod env;
pub mod fixed_provider_reconciliation;
pub mod host;

pub use fixed_provider_reconciliation::perform_fixed_provider_reconciliation_once;
pub mod oauth_token_refresh;
pub mod pool_quota_probe;
pub mod pool_quota_probe_coordinator;
pub mod provider_checkin;
pub mod provider_quota_alert;
pub mod runners;
pub mod worker_loops;
pub mod worker_policy;

pub use worker_loops::{
    run_audit_cleanup_worker_loop, run_db_maintenance_worker_loop,
    run_gemini_file_mapping_cleanup_worker_loop, run_oauth_token_refresh_worker_loop,
    run_pending_cleanup_worker_loop, run_pool_monitor_worker_loop,
    run_provider_checkin_worker_loop, run_provider_quota_alert_worker_loop,
    run_request_candidate_cleanup_worker_loop, run_stats_aggregation_worker_loop,
    run_stats_hourly_aggregation_worker_loop, run_usage_cleanup_worker_loop,
    run_wallet_daily_usage_aggregation_worker_loop,
};

pub use runners::{
    run_audit_cleanup_once, run_db_maintenance_once, run_gemini_file_mapping_cleanup_once,
    run_pending_cleanup_once, run_pool_monitor_once, run_provider_checkin_once,
    run_stats_aggregation_once, run_stats_hourly_aggregation_once, run_usage_cleanup_once,
    run_wallet_daily_usage_aggregation_once, start_manual_usage_cleanup_task,
    ManualUsageCleanupError,
};

pub use provider_quota_alert::{perform_provider_quota_alert_once, ProviderQuotaAlertRunSummary};

pub use pool_quota_probe_coordinator::{
    PoolQuotaProbeReplenishCoordinator, PoolQuotaProbeReplenishGuard,
    PoolQuotaProbeReplenishSnapshot,
};
pub use provider_checkin::{perform_provider_checkin_once, ProviderCheckinRunSummary};
pub mod pool_score_rebuild;

mod audit_cleanup;
mod cleanup_runs;
mod config;
mod db_maintenance;
mod pending_cleanup;
mod request_candidate_cleanup;
mod schedule;
mod stats_daily;
mod stats_hourly;
mod usage_cleanup;
mod usage_counter_flush;
mod wallet_daily_usage;

use std::time::{SystemTime, UNIX_EPOCH};

use aether_data_contracts::repository::usage::UsageCleanupSummary;
use aether_gateway_data::GatewayDataState;
use chrono::Weekday;

pub use audit_cleanup::{cleanup_audit_logs_once, cleanup_audit_logs_with};
pub use cleanup_runs::{
    cleanup_data_layer_error_category, cleanup_run_is_stale_processing, cleanup_task_lock_key,
    cleanup_task_record, initial_task_summary, list_admin_cleanup_run_records,
    mark_stale_cleanup_runs, parse_cleanup_run_records, record_admin_cleanup_run,
    record_completed_cleanup_run, record_failed_cleanup_run, request_body_cleanup_record,
    AdminCleanupRunRecord, AdminCleanupTaskKind, CLEANUP_ERROR_INTERNAL, CLEANUP_ERROR_TIMED_OUT,
    CLEANUP_TASK_LOCK_KEY_PREFIX, CLEANUP_TASK_LOCK_TTL, USAGE_CLEANUP_KIND,
};
pub use config::{
    pending_cleanup_batch_size, pending_cleanup_timeout_minutes, system_config_bool,
    system_config_string, system_config_u64, system_config_usize, usage_cleanup_settings,
    usage_cleanup_window, usage_cleanup_window_with_override,
};
pub use db_maintenance::{
    perform_db_maintenance_once, run_db_maintenance_with, DbMaintenanceRunSummary,
};
pub use pending_cleanup::{
    cleanup_stale_pending_requests_once, plan_pending_cleanup_batch, FailedPendingUsageRow,
    PendingCleanupBatchPlan, PendingCleanupSummary, StalePendingUsageRow,
};
pub use request_candidate_cleanup::{
    cleanup_request_candidates_once, run_request_candidate_cleanup_once,
};
pub use schedule::{
    duration_until_next_daily_run, duration_until_next_db_maintenance_run,
    duration_until_next_stats_aggregation_run, duration_until_next_stats_hourly_aggregation_run,
    local_day_start_utc, maintenance_timezone, next_daily_run_after, next_db_maintenance_run_after,
    next_stats_aggregation_run_after, next_stats_hourly_aggregation_run_after, parse_hhmm_time,
    provider_checkin_schedule, resolve_local_scheduled_time, stats_aggregation_target_day,
    stats_hourly_aggregation_target_hour, wallet_daily_usage_aggregation_target,
    WalletDailyUsageAggregationTarget,
};
pub use stats_daily::perform_stats_aggregation_once;
pub use stats_hourly::{perform_overview_rebuild_once, perform_stats_hourly_aggregation_once};
pub use usage_cleanup::{
    perform_automatic_usage_cleanup_once, perform_manual_usage_cleanup_once,
    perform_usage_cleanup_once, perform_usage_cleanup_once_with_override,
    preview_manual_usage_cleanup, usage_cleanup_window_for_mode, ManualUsageCleanupMode,
    ManualUsageCleanupOptions, ManualUsageCleanupPreview,
};
pub use usage_counter_flush::{
    cleanup_processed_usage_counter_deltas_once, merge_usage_counter_health_snapshots,
    run_usage_counter_flush_once, run_usage_counter_flush_worker_loop,
    usage_counter_exact_health_metric_samples, usage_counter_pending_health_metric_samples,
    usage_counter_pending_health_metric_samples_with_timeout, UsageCounterFlushRuntimeMetrics,
    UsageCounterFlushWorkerConfig,
};
pub use wallet_daily_usage::{
    perform_wallet_daily_usage_aggregation_once, WalletDailyUsageAggregationSummary,
};

pub const AUDIT_LOG_CLEANUP_INTERVAL: std::time::Duration =
    std::time::Duration::from_secs(24 * 60 * 60);
pub const GEMINI_FILE_MAPPING_CLEANUP_INTERVAL: std::time::Duration =
    std::time::Duration::from_secs(60 * 60);
pub const PENDING_CLEANUP_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5 * 60);
pub const POOL_MONITOR_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5 * 60);
pub const OAUTH_TOKEN_REFRESH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);
pub const PROVIDER_CHECKIN_CONCURRENCY: usize = 3;
pub const PROVIDER_QUOTA_ALERT_CONCURRENCY: usize = 3;
pub const PROVIDER_QUOTA_ALERT_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);
pub const PROVIDER_CHECKIN_DEFAULT_TIME: &str = "01:05";
pub const REQUEST_CANDIDATE_CLEANUP_INTERVAL: std::time::Duration =
    std::time::Duration::from_secs(24 * 60 * 60);
pub const STATS_DAILY_AGGREGATION_HOUR: u32 = 0;
pub const STATS_DAILY_AGGREGATION_MINUTE: u32 = 5;
pub const STATS_HOURLY_AGGREGATION_MINUTE: u32 = 5;
pub const USAGE_CLEANUP_HOUR: u32 = 3;
pub const USAGE_CLEANUP_MINUTE: u32 = 0;
pub const WALLET_DAILY_USAGE_AGGREGATION_HOUR: u32 = 0;
pub const WALLET_DAILY_USAGE_AGGREGATION_MINUTE: u32 = 10;
pub const DB_MAINTENANCE_WEEKLY_INTERVAL: chrono::Duration = chrono::Duration::days(7);
pub const DB_MAINTENANCE_WEEKDAY: Weekday = Weekday::Sun;
pub const DB_MAINTENANCE_HOUR: u32 = 5;
pub const DB_MAINTENANCE_MINUTE: u32 = 0;
pub const MAINTENANCE_DEFAULT_TIMEZONE: &str = "Asia/Shanghai";
pub const DB_MAINTENANCE_TABLES: &[&str] = &["usage", "request_candidates", "audit_logs"];
pub const MAX_ADMIN_STATS_REBUILD_BUCKETS: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageCleanupSettings {
    pub detail_retention_days: u64,
    pub header_retention_days: u64,
    pub log_retention_days: u64,
    pub batch_size: usize,
    pub auto_delete_expired_keys: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct AdminSystemCleanupSummary {
    pub audit_logs_deleted: usize,
    pub request_candidates_deleted: usize,
    pub pending_failed: usize,
    pub pending_recovered: usize,
    pub usage: UsageCleanupSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct AdminStatsRebuildSummary {
    pub hourly_buckets: usize,
    pub daily_buckets: usize,
    pub capped: bool,
}

pub async fn run_admin_system_cleanup_once(
    data: &GatewayDataState,
) -> Result<AdminSystemCleanupSummary, aether_data::DataLayerError> {
    let audit_logs_deleted = cleanup_audit_logs_once(data).await?;
    let request_candidates_deleted = cleanup_request_candidates_once(data).await?;
    let pending = cleanup_stale_pending_requests_once(data).await?;
    let usage = perform_usage_cleanup_once(data).await?;

    Ok(AdminSystemCleanupSummary {
        audit_logs_deleted,
        request_candidates_deleted,
        pending_failed: pending.failed,
        pending_recovered: pending.recovered,
        usage,
    })
}

pub async fn rebuild_admin_stats_once(
    data: &GatewayDataState,
) -> Result<AdminStatsRebuildSummary, aether_data::DataLayerError> {
    let now_utc = chrono::Utc::now();
    let mut summary = AdminStatsRebuildSummary::default();

    if data.has_stats_hourly_aggregation_backend() {
        let input = aether_data::StatsHourlyAggregationInput {
            target_hour_utc: stats_hourly_aggregation_target_hour(now_utc),
            aggregated_at: now_utc,
        };
        while data.aggregate_stats_hourly(&input).await?.is_some() {
            summary.hourly_buckets = summary.hourly_buckets.saturating_add(1);
            if summary.hourly_buckets >= MAX_ADMIN_STATS_REBUILD_BUCKETS {
                summary.capped = true;
                break;
            }
        }
    }

    if data.has_stats_daily_aggregation_backend() {
        let input = aether_data::StatsDailyAggregationInput {
            target_day_utc: stats_aggregation_target_day(now_utc),
            aggregated_at: now_utc,
        };
        while data.aggregate_stats_daily(&input).await?.is_some() {
            summary.daily_buckets = summary.daily_buckets.saturating_add(1);
            if summary.daily_buckets >= MAX_ADMIN_STATS_REBUILD_BUCKETS {
                summary.capped = true;
                break;
            }
        }
    }

    Ok(summary)
}

pub async fn cleanup_expired_gemini_file_mappings_once(
    data: &GatewayDataState,
) -> Result<usize, aether_data::DataLayerError> {
    data.delete_expired_gemini_file_mappings(now_unix_secs())
        .await
}

pub fn summarize_database_pool(
    data: &GatewayDataState,
) -> Option<aether_data::DatabasePoolSummary> {
    data.database_pool_summary()
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}
