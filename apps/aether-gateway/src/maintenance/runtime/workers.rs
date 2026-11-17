use std::sync::Arc;

use aether_gateway_maintenance_core::{
    maintenance_timezone, run_usage_counter_flush_worker_loop, UsageCounterFlushRuntimeMetrics,
    UsageCounterFlushWorkerConfig,
};
use aether_gateway_maintenance_core::{
    run_audit_cleanup_worker_loop, run_db_maintenance_worker_loop,
    run_gemini_file_mapping_cleanup_worker_loop, run_oauth_token_refresh_worker_loop,
    run_pending_cleanup_worker_loop, run_pool_monitor_worker_loop,
    run_provider_checkin_worker_loop, run_provider_quota_alert_worker_loop,
    run_request_candidate_cleanup_worker_loop, run_stats_aggregation_worker_loop,
    run_stats_hourly_aggregation_worker_loop, run_usage_cleanup_worker_loop,
    run_wallet_daily_usage_aggregation_worker_loop,
};

use crate::AppState;

pub(crate) fn spawn_audit_cleanup_worker(app: AppState) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_audit_log_reader() {
        return None;
    }

    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_AUDIT_CLEANUP,
        |app| async move {
            run_audit_cleanup_worker_loop(app.data).await;
        },
    ))
}

pub(crate) fn spawn_db_maintenance_worker(app: AppState) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_database_maintenance_backend() {
        return None;
    }

    let timezone = maintenance_timezone();
    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_DB_MAINTENANCE,
        move |app| async move {
            run_db_maintenance_worker_loop(app.data, timezone).await;
        },
    ))
}

pub(crate) fn spawn_wallet_daily_usage_aggregation_worker(
    app: AppState,
) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_wallet_daily_usage_aggregation_backend() {
        return None;
    }

    let timezone = maintenance_timezone();
    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_WALLET_DAILY_USAGE_AGG,
        move |app| async move {
            run_wallet_daily_usage_aggregation_worker_loop(app.data, timezone).await;
        },
    ))
}

pub(crate) fn spawn_stats_aggregation_worker(app: AppState) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_stats_daily_aggregation_backend() {
        return None;
    }

    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_STATS_DAILY_AGG,
        |app| async move {
            let data = app.data.clone();
            run_stats_aggregation_worker_loop(&app, data).await;
        },
    ))
}

pub(crate) fn spawn_usage_cleanup_worker(app: AppState) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_usage_writer() && !app.data.has_settlement_writer() {
        return None;
    }

    let timezone = maintenance_timezone();
    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_USAGE_CLEANUP,
        move |app| async move {
            run_usage_cleanup_worker_loop(app.data, timezone).await;
        },
    ))
}

pub(crate) fn spawn_usage_counter_flush_worker(
    app: AppState,
    metrics: Arc<UsageCounterFlushRuntimeMetrics>,
) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_usage_counter_flush_backend() {
        return None;
    }

    let config = UsageCounterFlushWorkerConfig::from_env();
    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_USAGE_COUNTER_FLUSH,
        move |app| {
            let metrics = metrics.clone();
            let config = config.clone();
            async move {
                run_usage_counter_flush_worker_loop(app.data, metrics, config).await;
            }
        },
    ))
}

pub(crate) fn spawn_provider_checkin_worker(
    state: AppState,
) -> Option<tokio::task::JoinHandle<()>> {
    if !state.has_provider_catalog_data_reader() {
        return None;
    }

    let timezone = maintenance_timezone();
    Some(crate::task_runtime::spawn_singleton_worker(
        state,
        aether_task_runtime::registry::TASK_KEY_PROVIDER_CHECKIN,
        move |state| async move {
            let data = state.data.clone();
            run_provider_checkin_worker_loop(&state, data, timezone).await;
        },
    ))
}

pub(crate) fn spawn_provider_quota_alert_worker(
    state: AppState,
) -> Option<tokio::task::JoinHandle<()>> {
    if !state.has_provider_catalog_data_reader() {
        return None;
    }

    Some(crate::task_runtime::spawn_singleton_worker(
        state,
        aether_task_runtime::registry::TASK_KEY_PROVIDER_QUOTA_ALERT,
        |state| async move {
            let data = state.data.clone();
            run_provider_quota_alert_worker_loop(&state, data).await;
        },
    ))
}

pub(crate) fn spawn_oauth_token_refresh_worker(
    state: AppState,
) -> Option<tokio::task::JoinHandle<()>> {
    if !state.has_provider_catalog_data_reader() || !state.has_provider_catalog_data_writer() {
        return None;
    }

    Some(crate::task_runtime::spawn_singleton_worker(
        state,
        aether_task_runtime::registry::TASK_KEY_OAUTH_TOKEN_REFRESH,
        |state| async move {
            let data = state.data.clone();
            run_oauth_token_refresh_worker_loop(&state, data).await;
        },
    ))
}

pub(crate) fn spawn_gemini_file_mapping_cleanup_worker(
    app: AppState,
) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_gemini_file_mapping_writer() {
        return None;
    }

    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_GEMINI_FILES_CLEANUP,
        |app| async move {
            run_gemini_file_mapping_cleanup_worker_loop(app.data).await;
        },
    ))
}

pub(crate) fn spawn_pending_cleanup_worker(app: AppState) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_usage_writer() && !app.data.has_referral_data_backend() {
        return None;
    }

    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_PENDING_CLEANUP,
        |app| async move {
            run_pending_cleanup_worker_loop(app.data).await;
        },
    ))
}

pub(crate) fn spawn_pool_monitor_worker(app: AppState) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_database_pool_summary() {
        return None;
    }

    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_POOL_MONITOR,
        |app| async move {
            run_pool_monitor_worker_loop(app.data).await;
        },
    ))
}

pub(crate) fn spawn_stats_hourly_aggregation_worker(
    app: AppState,
) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_stats_hourly_aggregation_backend() {
        return None;
    }

    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_STATS_HOURLY_AGG,
        |app| async move {
            let data = app.data.clone();
            run_stats_hourly_aggregation_worker_loop(&app, data).await;
        },
    ))
}

pub(crate) fn spawn_request_candidate_cleanup_worker(
    app: AppState,
) -> Option<tokio::task::JoinHandle<()>> {
    if !app.data.has_request_candidate_writer() {
        return None;
    }

    Some(crate::task_runtime::spawn_singleton_worker(
        app,
        aether_task_runtime::registry::TASK_KEY_REQUEST_CANDIDATE_CLEANUP,
        |app| async move {
            run_request_candidate_cleanup_worker_loop(app.data).await;
        },
    ))
}
