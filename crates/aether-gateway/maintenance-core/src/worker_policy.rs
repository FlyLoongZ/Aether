//! The decisions a maintenance worker makes between ticks: whether to defer, how
//! many catch-up buckets one burst may run, and what to do when a burst ends.
//!
//! These are pure functions over facts the caller has already read, so a change
//! to any of them shows up in this module's tests instead of in a spawned loop
//! nobody can observe.

use std::time::{Duration, Instant};

use aether_gateway_data::GatewayDataState;
use tracing::debug;

/// How many daily buckets one stats-aggregation burst may process before it stops
/// sleeping and starts a new burst.
pub const STATS_DAILY_CATCH_UP_BURST_LIMIT: usize = 14;
/// The same ceiling for the hourly sweep: three days of backlog.
pub const STATS_HOURLY_CATCH_UP_BURST_LIMIT: usize = 72;
/// Cold start authentication and the first navigation get this long before
/// catch-up work starts competing for database CPU and I/O.
pub const STATS_AGGREGATION_STARTUP_GRACE: Duration = Duration::from_secs(15);
/// Between two catch-up buckets, so backfill does not crowd out foreground work.
pub const STATS_CATCH_UP_BUCKET_PAUSE: Duration = Duration::from_secs(10);
/// How long a worker sleeps before retrying after it deferred.
pub const MAINTENANCE_PRESSURE_RETRY_INTERVAL: Duration = Duration::from_secs(30);
/// At most one stats aggregation (daily or hourly) runs per process.
pub static STATS_AGGREGATION_GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

pub fn log_maintenance_worker_failure(
    worker: &'static str,
    phase: &'static str,
    error: &impl std::fmt::Debug,
) {
    tracing::warn!(
        event_name = "maintenance_worker_failed",
        log_type = "ops",
        worker,
        phase,
        error = ?error,
        "gateway maintenance worker failed"
    );
}

/// Sleep and re-check until the database pool has an idle reserve again.
///
/// The four scheduled workers that align to a wall-clock slot all share this
/// shape: sleep until the slot, then refuse to run until pressure clears.
pub async fn defer_until_pressure_clears(
    data: &GatewayDataState,
    worker: &'static str,
    deferred_since: &mut Option<Instant>,
) {
    loop {
        if !should_defer_for_database_pressure(data, worker, deferred_since) {
            return;
        }
        tokio::time::sleep(MAINTENANCE_PRESSURE_RETRY_INTERVAL).await;
    }
}

/// Log a failed tick and keep the loop alive.
pub fn log_failure<T, E: std::fmt::Debug>(
    worker: &'static str,
    phase: &'static str,
    result: Result<T, E>,
) {
    if let Err(err) = result {
        log_maintenance_worker_failure(worker, phase, &err);
    }
}

/// Whether the database pool has no idle reserve left for maintenance work.
pub fn database_pool_under_maintenance_pressure(data: &GatewayDataState) -> bool {
    data.database_pool_summary().is_some_and(|summary| {
        GatewayDataState::database_pool_summary_under_maintenance_pressure(&summary)
    })
}

/// Defer a maintenance tick while the database pool has no idle reserve.
///
/// `deferred_since` is the caller's clock: it is set on the first deferred tick
/// and cleared as soon as pressure is gone, and
/// `should_defer_maintenance_for_pool_pressure_state` decides how long a run of
/// deferrals may last before the worker runs anyway.
pub fn should_defer_for_database_pressure(
    data: &GatewayDataState,
    worker: &'static str,
    deferred_since: &mut Option<Instant>,
) -> bool {
    let Some(summary) = data.database_pool_summary() else {
        *deferred_since = None;
        return false;
    };
    if !GatewayDataState::should_defer_maintenance_for_pool_pressure_state(
        GatewayDataState::database_pool_summary_under_maintenance_pressure(&summary),
        deferred_since,
    ) {
        return false;
    }

    debug!(
        event_name = "maintenance_worker_deferred",
        log_type = "ops",
        worker,
        driver = "postgres",
        checked_out = summary.checked_out,
        pool_size = summary.pool_size,
        idle = summary.idle,
        idle_reserve = GatewayDataState::maintenance_pool_idle_reserve(&summary),
        max_connections = summary.max_connections,
        usage_rate = summary.usage_rate,
        "gateway maintenance worker deferred because database pool has no idle reserve"
    );
    true
}

/// Stats aggregation defers for the database pool **and** for foreground
/// traffic: unlike the retention sweeps it competes with the requests it is
/// aggregating.
pub fn should_defer_stats_aggregation_for(
    database_pool_pressure: bool,
    foreground_requests_in_flight: usize,
    worker: &'static str,
    deferred_since: &mut Option<Instant>,
) -> bool {
    if !GatewayDataState::should_defer_maintenance_for_pool_pressure_state(
        database_pool_pressure || foreground_requests_in_flight > 0,
        deferred_since,
    ) {
        return false;
    }

    debug!(
        event_name = "maintenance_worker_deferred",
        log_type = "ops",
        worker,
        database_pool_pressure,
        foreground_requests_in_flight,
        "gateway stats aggregation deferred for foreground traffic"
    );
    true
}

/// What a stats-aggregation loop does after one burst of catch-up buckets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatsCatchUpStep {
    /// A tick deferred: sleep [`MAINTENANCE_PRESSURE_RETRY_INTERVAL`] and re-check.
    RetryAfterPressure,
    /// The burst ceiling was reached: start the next burst with no sleep, so a
    /// large backlog drains in consecutive bursts instead of waiting a full
    /// aggregation period between them.
    StartNextBurst,
    /// Nothing left to catch up: sleep until the next scheduled run.
    SleepUntilNextRun(Duration),
}

/// The three-way decision at the end of a catch-up burst.
///
/// Deferral wins over an exhausted burst: a tick that deferred never counted
/// towards `processed`, so retrying the pressure check is the only way forward.
pub fn stats_catch_up_step(
    processed: usize,
    burst_limit: usize,
    deferred: bool,
    idle_sleep: Duration,
) -> StatsCatchUpStep {
    if deferred {
        return StatsCatchUpStep::RetryAfterPressure;
    }
    if processed >= burst_limit {
        return StatsCatchUpStep::StartNextBurst;
    }
    StatsCatchUpStep::SleepUntilNextRun(idle_sleep)
}

#[cfg(test)]
mod tests {
    use super::{stats_catch_up_step, StatsCatchUpStep};
    use std::time::Duration;

    const IDLE: Duration = Duration::from_secs(3_600);

    #[test]
    fn deferral_outranks_an_exhausted_burst() {
        assert_eq!(
            stats_catch_up_step(14, 14, true, IDLE),
            StatsCatchUpStep::RetryAfterPressure
        );
    }

    #[test]
    fn an_exhausted_burst_reschedules_without_sleeping() {
        assert_eq!(
            stats_catch_up_step(14, 14, false, IDLE),
            StatsCatchUpStep::StartNextBurst
        );
    }

    #[test]
    fn a_partial_burst_waits_for_the_next_scheduled_run() {
        assert_eq!(
            stats_catch_up_step(13, 14, false, IDLE),
            StatsCatchUpStep::SleepUntilNextRun(IDLE)
        );
        assert_eq!(
            stats_catch_up_step(0, 14, false, IDLE),
            StatsCatchUpStep::SleepUntilNextRun(IDLE)
        );
    }
}
