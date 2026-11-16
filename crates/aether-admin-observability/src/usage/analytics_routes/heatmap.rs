use crate::host::ObservabilityHost;
use aether_admin_api::AdminAppState;
use aether_admin_values::observability::stats::round_to;
use aether_admin_values::observability::usage::{
    admin_usage_data_unavailable_response, ADMIN_USAGE_DATA_UNAVAILABLE_DETAIL,
};
use aether_contracts::ContractError;
use aether_data_contracts::repository::usage::{StoredUsageDailySummary, UsageDailyHeatmapQuery};
use axum::{
    body::Body,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::collections::BTreeMap;

pub async fn build_admin_usage_heatmap_response<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<Response<Body>, ContractError> {
    if !state.data().has_usage_reader() {
        return Ok(admin_usage_data_unavailable_response(
            ADMIN_USAGE_DATA_UNAVAILABLE_DETAIL,
        ));
    }
    let today = chrono::Utc::now().date_naive();
    let start_date = today
        .checked_sub_signed(chrono::Duration::days(364))
        .unwrap_or(today);
    let created_from_unix_secs = u64::try_from(
        chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(
            start_date.and_hms_opt(0, 0, 0).unwrap_or_default(),
            chrono::Utc,
        )
        .timestamp(),
    )
    .unwrap_or_default();

    let summaries =
        build_admin_heatmap_summaries(state, created_from_unix_secs, start_date, today).await?;

    let grouped: BTreeMap<String, _> = summaries.into_iter().map(|s| (s.date.clone(), s)).collect();

    let mut max_requests = 0_u64;
    let mut active_days = 0_u64;
    let mut cursor = start_date;
    let mut days = Vec::new();
    while cursor <= today {
        let date_str = cursor.to_string();
        let (requests, total_tokens, total_cost, actual_total_cost) =
            if let Some(s) = grouped.get(&date_str) {
                (
                    s.requests,
                    s.total_tokens,
                    s.total_cost_usd,
                    s.actual_total_cost_usd,
                )
            } else {
                (0, 0, 0.0, 0.0)
            };
        max_requests = max_requests.max(requests);
        if requests > 0 {
            active_days = active_days.saturating_add(1);
        }
        days.push(json!({
            "date": date_str,
            "requests": requests,
            "total_tokens": total_tokens,
            "total_cost": round_to(total_cost, 6),
            "actual_total_cost": round_to(actual_total_cost, 6),
        }));
        cursor = cursor
            .checked_add_signed(chrono::Duration::days(1))
            .unwrap_or(today + chrono::Duration::days(1));
    }

    Ok(Json(json!({
        "start_date": start_date.to_string(),
        "end_date": today.to_string(),
        "total_days": days.len(),
        "active_days": active_days,
        "max_requests": max_requests,
        "days": days,
    }))
    .into_response())
}

async fn build_admin_heatmap_summaries<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    created_from_unix_secs: u64,
    _start_date: chrono::NaiveDate,
    _today: chrono::NaiveDate,
) -> Result<Vec<StoredUsageDailySummary>, ContractError> {
    let query = UsageDailyHeatmapQuery {
        created_from_unix_secs,
        user_id: None,
        admin_mode: true,
    };
    let mut summaries = state
        .data()
        .summarize_usage_daily_heatmap(&query)
        .await
        .map_err(crate::data_layer_error)?;
    summaries.sort_by(|left, right| left.date.cmp(&right.date));
    Ok(summaries)
}
