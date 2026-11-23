//! The thirteen worker loops. Each `spawn_*` in the binary checks the capability
//! gate, then hands the loop two inputs: the host for anything that writes, and the
//! data state for everything that reads.
//!
//! Eight loops need only the data state. Five take the host as well: three run a
//! runner generic over its host, and the two stats sweeps read
//! `foreground_requests_in_flight` because they defer for foreground traffic as
//! well as for the pool.
//!
//! Timing is uniform: the same intervals, `MissedTickBehavior` and startup tick,
//! and the same deferral through
//! [`should_defer_for_database_pressure`](crate::worker_policy::should_defer_for_database_pressure).

use std::sync::Arc;
use std::time::Duration;

use aether_domain_provider::host::ProviderHost;
use aether_gateway_data::GatewayDataState;
use aether_system_config::{SecretOpener, SystemConfigSource};
use chrono::Utc;
use chrono_tz::Tz;
use tracing::warn;

use crate::host::MaintenanceHost;
use crate::oauth_token_refresh::perform_oauth_token_refresh_once;
use crate::provider_quota_alert::perform_provider_quota_alert_once;
use crate::runners::run_provider_checkin_once;
use crate::schedule::{parse_hhmm_time, provider_checkin_schedule};
use crate::worker_policy::{
    database_pool_under_maintenance_pressure, defer_until_pressure_clears, log_failure,
    log_maintenance_worker_failure, should_defer_for_database_pressure,
    should_defer_stats_aggregation_for, stats_catch_up_step, StatsCatchUpStep,
    MAINTENANCE_PRESSURE_RETRY_INTERVAL, STATS_AGGREGATION_GATE, STATS_AGGREGATION_STARTUP_GRACE,
    STATS_CATCH_UP_BUCKET_PAUSE, STATS_DAILY_CATCH_UP_BURST_LIMIT,
    STATS_HOURLY_CATCH_UP_BURST_LIMIT,
};
use crate::{
    duration_until_next_daily_run, duration_until_next_db_maintenance_run,
    duration_until_next_stats_aggregation_run, duration_until_next_stats_hourly_aggregation_run,
    run_audit_cleanup_once, run_db_maintenance_once, run_gemini_file_mapping_cleanup_once,
    run_pending_cleanup_once, run_pool_monitor_once, run_request_candidate_cleanup_once,
    run_stats_aggregation_once, run_stats_hourly_aggregation_once, run_usage_cleanup_once,
    run_wallet_daily_usage_aggregation_once, AUDIT_LOG_CLEANUP_INTERVAL,
    GEMINI_FILE_MAPPING_CLEANUP_INTERVAL, OAUTH_TOKEN_REFRESH_INTERVAL, PENDING_CLEANUP_INTERVAL,
    POOL_MONITOR_INTERVAL, PROVIDER_CHECKIN_DEFAULT_TIME, PROVIDER_QUOTA_ALERT_INTERVAL,
    REQUEST_CANDIDATE_CLEANUP_INTERVAL, USAGE_CLEANUP_HOUR, USAGE_CLEANUP_MINUTE,
    WALLET_DAILY_USAGE_AGGREGATION_HOUR, WALLET_DAILY_USAGE_AGGREGATION_MINUTE,
};

/// Fixed-interval worker: one tick immediately, then every `interval`.
fn tick_interval(interval: Duration) -> tokio::time::Interval {
    let mut interval = tokio::time::interval(interval);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    interval
}

pub async fn run_audit_cleanup_worker_loop(data: Arc<GatewayDataState>) {
    log_failure(
        "audit_cleanup",
        "startup",
        run_audit_cleanup_once(&data).await,
    );
    let mut interval = tick_interval(AUDIT_LOG_CLEANUP_INTERVAL);
    interval.tick().await;
    let mut deferred_since = None;
    loop {
        interval.tick().await;
        if should_defer_for_database_pressure(&data, "audit_cleanup", &mut deferred_since) {
            continue;
        }
        log_failure("audit_cleanup", "tick", run_audit_cleanup_once(&data).await);
    }
}

pub async fn run_db_maintenance_worker_loop(data: Arc<GatewayDataState>, timezone: Tz) {
    let mut deferred_since = None;
    loop {
        tokio::time::sleep(duration_until_next_db_maintenance_run(Utc::now(), timezone)).await;
        defer_until_pressure_clears(&data, "db_maintenance", &mut deferred_since).await;
        log_failure(
            "db_maintenance",
            "tick",
            run_db_maintenance_once(&data).await,
        );
    }
}

pub async fn run_wallet_daily_usage_aggregation_worker_loop(
    data: Arc<GatewayDataState>,
    timezone: Tz,
) {
    let mut deferred_since = None;
    loop {
        tokio::time::sleep(duration_until_next_daily_run(
            Utc::now(),
            timezone,
            WALLET_DAILY_USAGE_AGGREGATION_HOUR,
            WALLET_DAILY_USAGE_AGGREGATION_MINUTE,
        ))
        .await;
        defer_until_pressure_clears(&data, "wallet_daily_usage_aggregation", &mut deferred_since)
            .await;
        log_failure(
            "wallet_daily_usage_aggregation",
            "tick",
            run_wallet_daily_usage_aggregation_once(&data).await,
        );
    }
}

pub async fn run_usage_cleanup_worker_loop(data: Arc<GatewayDataState>, timezone: Tz) {
    let mut deferred_since = None;
    loop {
        tokio::time::sleep(duration_until_next_daily_run(
            Utc::now(),
            timezone,
            USAGE_CLEANUP_HOUR,
            USAGE_CLEANUP_MINUTE,
        ))
        .await;
        defer_until_pressure_clears(&data, "usage_cleanup", &mut deferred_since).await;
        log_failure("usage_cleanup", "tick", run_usage_cleanup_once(&data).await);
    }
}

pub async fn run_gemini_file_mapping_cleanup_worker_loop(data: Arc<GatewayDataState>) {
    log_failure(
        "gemini_file_mapping_cleanup",
        "startup",
        run_gemini_file_mapping_cleanup_once(&data).await,
    );
    let mut interval = tick_interval(GEMINI_FILE_MAPPING_CLEANUP_INTERVAL);
    interval.tick().await;
    let mut deferred_since = None;
    loop {
        interval.tick().await;
        if should_defer_for_database_pressure(
            &data,
            "gemini_file_mapping_cleanup",
            &mut deferred_since,
        ) {
            continue;
        }
        log_failure(
            "gemini_file_mapping_cleanup",
            "tick",
            run_gemini_file_mapping_cleanup_once(&data).await,
        );
    }
}

pub async fn run_pending_cleanup_worker_loop(data: Arc<GatewayDataState>) {
    log_failure(
        "pending_cleanup",
        "startup",
        run_pending_cleanup_once(&data).await,
    );
    let mut interval = tick_interval(PENDING_CLEANUP_INTERVAL);
    interval.tick().await;
    let mut deferred_since = None;
    loop {
        interval.tick().await;
        if should_defer_for_database_pressure(&data, "pending_cleanup", &mut deferred_since) {
            continue;
        }
        log_failure(
            "pending_cleanup",
            "tick",
            run_pending_cleanup_once(&data).await,
        );
    }
}

pub async fn run_pool_monitor_worker_loop(data: Arc<GatewayDataState>) {
    let mut interval = tick_interval(POOL_MONITOR_INTERVAL);
    interval.tick().await;
    loop {
        interval.tick().await;
        run_pool_monitor_once(&data);
    }
}

pub async fn run_request_candidate_cleanup_worker_loop(data: Arc<GatewayDataState>) {
    log_failure(
        "request_candidate_cleanup",
        "startup",
        run_request_candidate_cleanup_once(&data).await,
    );
    let mut interval = tick_interval(REQUEST_CANDIDATE_CLEANUP_INTERVAL);
    interval.tick().await;
    let mut deferred_since = None;
    loop {
        interval.tick().await;
        if should_defer_for_database_pressure(
            &data,
            "request_candidate_cleanup",
            &mut deferred_since,
        ) {
            continue;
        }
        log_failure(
            "request_candidate_cleanup",
            "tick",
            run_request_candidate_cleanup_once(&data).await,
        );
    }
}

pub async fn run_provider_checkin_worker_loop<H: ProviderHost + MaintenanceHost + Sync + ?Sized>(
    state: &H,
    data: Arc<GatewayDataState>,
    timezone: Tz,
) {
    let mut deferred_since = None;
    loop {
        let (hour, minute) = match provider_checkin_schedule(&data).await {
            Ok(schedule) => schedule,
            Err(err) => {
                warn!(
                    event_name = "maintenance_schedule_lookup_failed",
                    log_type = "ops",
                    worker = "provider_checkin",
                    phase = "schedule_lookup",
                    error = %err,
                    fallback = PROVIDER_CHECKIN_DEFAULT_TIME,
                    "gateway provider checkin schedule lookup failed; falling back"
                );
                parse_hhmm_time(PROVIDER_CHECKIN_DEFAULT_TIME)
                    .expect("default provider checkin time should parse")
            }
        };
        tokio::time::sleep(duration_until_next_daily_run(
            Utc::now(),
            timezone,
            hour,
            minute,
        ))
        .await;
        defer_until_pressure_clears(&data, "provider_checkin", &mut deferred_since).await;
        log_failure(
            "provider_checkin",
            "tick",
            run_provider_checkin_once(state).await,
        );
    }
}

pub async fn run_provider_quota_alert_worker_loop<
    H: ProviderHost + MaintenanceHost + SystemConfigSource + SecretOpener + Sync,
>(
    state: &H,
    data: Arc<GatewayDataState>,
) {
    let mut interval = tick_interval(PROVIDER_QUOTA_ALERT_INTERVAL);
    interval.tick().await;
    let mut deferred_since = None;
    loop {
        interval.tick().await;
        if should_defer_for_database_pressure(&data, "provider_quota_alert", &mut deferred_since) {
            continue;
        }
        log_failure(
            "provider_quota_alert",
            "tick",
            perform_provider_quota_alert_once(state).await,
        );
    }
}

pub async fn run_oauth_token_refresh_worker_loop<H: MaintenanceHost + ?Sized>(
    state: &H,
    data: Arc<GatewayDataState>,
) {
    log_failure(
        "oauth_token_refresh",
        "startup",
        perform_oauth_token_refresh_once(state).await,
    );
    let mut interval = tick_interval(OAUTH_TOKEN_REFRESH_INTERVAL);
    interval.tick().await;
    let mut deferred_since = None;
    loop {
        interval.tick().await;
        if should_defer_for_database_pressure(&data, "oauth_token_refresh", &mut deferred_since) {
            continue;
        }
        log_failure(
            "oauth_token_refresh",
            "tick",
            perform_oauth_token_refresh_once(state).await,
        );
    }
}

pub async fn run_stats_aggregation_worker_loop<H: MaintenanceHost + Sync + ?Sized>(
    state: &H,
    data: Arc<GatewayDataState>,
) {
    let mut deferred_since = None;
    // Let cold-start authentication and the first navigation finish before
    // catch-up work starts competing for database CPU and I/O.
    tokio::time::sleep(STATS_AGGREGATION_STARTUP_GRACE).await;
    loop {
        let mut processed = 0_usize;
        let mut deferred = false;
        while processed < STATS_DAILY_CATCH_UP_BURST_LIMIT {
            let permit = STATS_AGGREGATION_GATE
                .acquire()
                .await
                .expect("stats aggregation gate should remain open");
            if should_defer_stats_aggregation_for(
                database_pool_under_maintenance_pressure(&data),
                state.foreground_requests_in_flight(),
                "stats_daily_aggregation",
                &mut deferred_since,
            ) {
                drop(permit);
                deferred = true;
                break;
            }
            match run_stats_aggregation_once(&data).await {
                Ok(true) => {
                    processed += 1;
                    tokio::time::sleep(STATS_CATCH_UP_BUCKET_PAUSE).await;
                    drop(permit);
                }
                Ok(false) => break,
                Err(err) => {
                    log_maintenance_worker_failure("stats_daily_aggregation", "tick", &err);
                    break;
                }
            }
        }

        match stats_catch_up_step(
            processed,
            STATS_DAILY_CATCH_UP_BURST_LIMIT,
            deferred,
            duration_until_next_stats_aggregation_run(Utc::now()),
        ) {
            StatsCatchUpStep::RetryAfterPressure => {
                tokio::time::sleep(MAINTENANCE_PRESSURE_RETRY_INTERVAL).await;
            }
            StatsCatchUpStep::StartNextBurst => {}
            StatsCatchUpStep::SleepUntilNextRun(idle) => {
                tokio::time::sleep(idle).await;
            }
        }
    }
}

pub async fn run_stats_hourly_aggregation_worker_loop<H: MaintenanceHost + Sync + ?Sized>(
    state: &H,
    data: Arc<GatewayDataState>,
) {
    // Both loops belong to the singleton lease future. Losing the lease, or
    // shutting down, drops them together; no detached task survives.
    let drain = run_overview_dirty_drain_loop(data.clone());
    let hourly = run_stats_hourly_catch_up_loop(state, data);
    tokio::join!(drain, hourly);
}

async fn run_overview_dirty_drain_loop(data: Arc<GatewayDataState>) {
    let mut deferred_since = None;
    // `Skip`, not `Delay`: a drain tick that arrived while the previous one was
    // still working is redundant, and catching up on it would only add load.
    let mut interval = tokio::time::interval(Duration::from_secs(10));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        if should_defer_for_database_pressure(&data, "overview_dirty_drain", &mut deferred_since) {
            continue;
        }
        // At most ten batches per tick; normal traffic and idle installations
        // stop after the first empty batch.
        for _ in 0..10 {
            match data.drain_overview_dirty_events(Utc::now()).await {
                Ok(0) => break,
                Ok(_) => tokio::task::yield_now().await,
                Err(err) => {
                    log_maintenance_worker_failure("overview_dirty_drain", "tick", &err);
                    break;
                }
            }
        }
    }
}

async fn run_stats_hourly_catch_up_loop<H: MaintenanceHost + Sync + ?Sized>(
    state: &H,
    data: Arc<GatewayDataState>,
) {
    let mut deferred_since = None;
    tokio::time::sleep(STATS_AGGREGATION_STARTUP_GRACE).await;
    loop {
        let mut processed = 0_usize;
        let mut deferred = false;
        while processed < STATS_HOURLY_CATCH_UP_BURST_LIMIT {
            let permit = STATS_AGGREGATION_GATE
                .acquire()
                .await
                .expect("stats aggregation gate should remain open");
            if should_defer_stats_aggregation_for(
                database_pool_under_maintenance_pressure(&data),
                state.foreground_requests_in_flight(),
                "stats_hourly_aggregation",
                &mut deferred_since,
            ) {
                drop(permit);
                deferred = true;
                break;
            }
            match run_stats_hourly_aggregation_once(&data).await {
                Ok(true) => {
                    processed += 1;
                    tokio::time::sleep(STATS_CATCH_UP_BUCKET_PAUSE).await;
                    drop(permit);
                }
                Ok(false) => break,
                Err(err) => {
                    log_maintenance_worker_failure("stats_hourly_aggregation", "tick", &err);
                    break;
                }
            }
        }

        match stats_catch_up_step(
            processed,
            STATS_HOURLY_CATCH_UP_BURST_LIMIT,
            deferred,
            duration_until_next_stats_hourly_aggregation_run(Utc::now()),
        ) {
            StatsCatchUpStep::RetryAfterPressure => {
                tokio::time::sleep(MAINTENANCE_PRESSURE_RETRY_INTERVAL).await;
            }
            StatsCatchUpStep::StartNextBurst => {}
            StatsCatchUpStep::SleepUntilNextRun(idle) => {
                tokio::time::sleep(idle).await;
            }
        }
    }
}
