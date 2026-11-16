use std::collections::HashSet;

use aether_data_contracts::DataLayerError;
use aether_gateway_data::GatewayDataState;
use chrono::Utc;

use crate::config::{pending_cleanup_batch_size, pending_cleanup_timeout_minutes};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PendingCleanupSummary {
    pub failed: usize,
    pub recovered: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StalePendingUsageRow {
    pub id: String,
    pub request_id: String,
    pub status: String,
    pub billing_status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedPendingUsageRow {
    pub id: String,
    pub error_message: String,
    pub should_void_billing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PendingCleanupBatchPlan {
    pub recovered_usage_ids: Vec<String>,
    pub recovered_request_ids: Vec<String>,
    pub failed_usage_rows: Vec<FailedPendingUsageRow>,
    pub failed_request_ids: Vec<String>,
}

pub async fn cleanup_stale_pending_requests_once(
    data: &GatewayDataState,
) -> Result<PendingCleanupSummary, DataLayerError> {
    if !data.has_usage_writer() {
        return Ok(PendingCleanupSummary::default());
    }
    if !data.supports_usage_cleanup() {
        // No retention semantics on this backend: nothing to reclaim, and the
        // caller still runs its referral reconciliation.
        return Ok(PendingCleanupSummary::default());
    }

    let timeout_minutes = pending_cleanup_timeout_minutes(data).await?;
    let batch_size = pending_cleanup_batch_size(data).await?;
    let now_unix_secs = Utc::now().timestamp().max(0) as u64;
    let cutoff_unix_secs = now_unix_secs.saturating_sub(timeout_minutes.saturating_mul(60));
    let summary = data
        .cleanup_stale_pending_requests(
            cutoff_unix_secs,
            now_unix_secs,
            timeout_minutes,
            batch_size,
        )
        .await?;

    Ok(PendingCleanupSummary {
        failed: summary.failed,
        recovered: summary.recovered,
    })
}

pub fn plan_pending_cleanup_batch(
    stale_rows: Vec<StalePendingUsageRow>,
    completed_request_ids: &HashSet<String>,
    timeout_minutes: u64,
) -> PendingCleanupBatchPlan {
    let mut plan = PendingCleanupBatchPlan::default();
    for row in stale_rows {
        if completed_request_ids.contains(&row.request_id) {
            plan.recovered_usage_ids.push(row.id);
            plan.recovered_request_ids.push(row.request_id);
            continue;
        }

        plan.failed_request_ids.push(row.request_id);
        plan.failed_usage_rows.push(FailedPendingUsageRow {
            id: row.id,
            error_message: format!(
                "请求超时: 状态 '{}' 超过 {} 分钟未完成",
                row.status, timeout_minutes
            ),
            should_void_billing: row.billing_status == "pending",
        });
    }
    plan
}
