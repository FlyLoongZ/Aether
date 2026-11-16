//! App-side maintenance runtime: the workers, the task leases, and everything
//! that needs `AppState`.
//!
//! The data-state-only half (retention sweeps, schedules, cleanup-run history)
//! lives in `aether-gateway-maintenance-core`; the dependency direction is
//! app → crate, never the reverse.

#[path = "runtime/account_self_check.rs"]
mod account_self_check;
#[path = "runtime/cleanup_runs.rs"]
mod cleanup_runs;
#[path = "runtime/fixed_provider_reconciliation.rs"]
mod fixed_provider_reconciliation;
#[path = "runtime/oauth_token_refresh.rs"]
mod oauth_token_refresh;
#[path = "runtime/pool_quota_probe.rs"]
mod pool_quota_probe;
#[path = "runtime/pool_score_rebuild.rs"]
mod pool_score_rebuild;
#[path = "runtime/provider_checkin.rs"]
mod provider_checkin;
#[path = "runtime/provider_quota_alert.rs"]
mod provider_quota_alert;
#[path = "runtime/runners.rs"]
mod runners;
#[cfg(test)]
#[path = "runtime/tests.rs"]
mod tests;
#[path = "runtime/workers.rs"]
mod workers;

pub(crate) use account_self_check::spawn_account_self_check_worker;
pub(crate) use cleanup_runs::{start_admin_system_purge_task, AdminCleanupTaskKind};
pub(crate) use fixed_provider_reconciliation::spawn_fixed_provider_reconciliation_task;
pub(crate) use oauth_token_refresh::perform_oauth_token_refresh_once;
pub(crate) use pool_quota_probe::{
    spawn_pool_quota_probe_replenish_for_request, spawn_pool_quota_probe_worker,
    PoolQuotaProbeReplenishCoordinator,
};
pub(crate) use pool_score_rebuild::spawn_pool_score_rebuild_worker;
pub(crate) use provider_checkin::perform_provider_checkin_once;
#[cfg(test)]
pub(crate) use provider_checkin::ProviderCheckinRunSummary;
pub(crate) use provider_quota_alert::perform_provider_quota_alert_once;
pub(crate) use runners::{start_manual_usage_cleanup_task, ManualUsageCleanupError};
pub(crate) use workers::*;

/// Names the app still reaches through `crate::maintenance::…` but that only
/// ever needed the data state, so they now live in the crate.
pub(crate) use aether_gateway_maintenance_core::{
    list_admin_cleanup_run_records, maintenance_timezone, preview_manual_usage_cleanup,
    record_completed_cleanup_run, run_admin_system_cleanup_once, AdminSystemCleanupSummary,
    UsageCounterFlushRuntimeMetrics,
};
