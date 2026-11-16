//! Cleanup-run history: the durable record of what maintenance ran, when, and
//! how it ended.
//!
//! Only the data-layer half lives here. Starting a purge task (the lease, the
//! `tokio::spawn`, the `AppState` calls) stayed in the app.

use std::time::Instant;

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
