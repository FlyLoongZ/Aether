//! The four strategy route bodies.
//!
//! Each returns a rendered `Response` rather than a payload: the shapes differ
//! (a list, a billing confirmation, a stats block, a reset confirmation) and the
//! existing `400`s carry `{"detail": …}` bodies the console already parses, so
//! re-shaping them into a value the caller re-wraps would only move the JSON one
//! function to the right.

use crate::host::ProviderHost;
use crate::shared::support::{normalize_provider_billing_type, parse_optional_rfc3339_instant};
use aether_admin_api::AdminAppState;
use aether_admin_observability::host::data_layer_error;
use aether_contracts::{rfc3339_utc_opt, ContractError};
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Deserialize)]
pub struct AdminProviderStrategyBillingRequest {
    pub(crate) billing_type: String,
    #[serde(default)]
    pub(crate) monthly_quota_usd: Option<f64>,
    #[serde(default = "default_provider_strategy_quota_reset_day")]
    pub(crate) quota_reset_day: u64,
    #[serde(default)]
    pub(crate) quota_last_reset_at: Option<String>,
    #[serde(default)]
    pub(crate) quota_expires_at: Option<String>,
    #[serde(default)]
    pub(crate) rpm_limit: Option<i32>,
    #[serde(default = "default_provider_strategy_provider_priority")]
    pub(crate) provider_priority: i32,
}

fn default_provider_strategy_quota_reset_day() -> u64 {
    30
}

fn default_provider_strategy_provider_priority() -> i32 {
    100
}

/// `GET .../strategies` — the catalogue, which holds exactly one entry.
///
/// The route is static: no host, no data layer, no provider. It exists because the
/// console renders a strategy picker and an empty picker is worse than a picker
/// with the one strategy the router actually implements.
pub fn build_provider_strategy_list_response() -> Response<Body> {
    Json(json!({
        "strategies": [{
            "name": "sticky_priority",
            "priority": 110,
            "version": "1.0.0",
            "description": "粘性优先级负载均衡策略，正常时始终使用同一提供商",
            "author": "System",
        }],
        "total": 1,
    }))
    .into_response()
}

/// `PUT .../providers/{id}/billing`.
///
/// Every rejection here is an `Ok(response)` with a `400`: the caller's request
/// was answerable, it was simply wrong. Only a host failure is `Err`.
pub async fn build_provider_strategy_update_billing_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: String,
    payload: AdminProviderStrategyBillingRequest,
) -> Result<Response<Body>, ContractError> {
    let Some(existing) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(admin_provider_strategy_provider_not_found_response());
    };

    let billing_type = match normalize_provider_billing_type(&payload.billing_type) {
        Ok(value) => value,
        Err(message) => {
            return Ok((
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": message })),
            )
                .into_response());
        }
    };
    if payload
        .monthly_quota_usd
        .is_some_and(|value| !value.is_finite() || value < 0.0)
    {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "monthly_quota_usd 必须是非负数" })),
        )
            .into_response());
    }
    if !(1..=365).contains(&payload.quota_reset_day) {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "quota_reset_day 必须是 1 到 365 之间的整数" })),
        )
            .into_response());
    }
    if !(0..=10_000).contains(&payload.provider_priority) {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "provider_priority 必须在 0 到 10000 之间" })),
        )
            .into_response());
    }

    // An absent instant means "keep the stored one": this is a billing form, not a
    // patch, so a field the console did not render must not be cleared.
    let quota_last_reset_at = match payload.quota_last_reset_at.as_deref() {
        Some(value) => match parse_optional_rfc3339_instant(value, "quota_last_reset_at") {
            Ok(value) => Some(value),
            Err(message) => {
                return Ok((
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": message })),
                )
                    .into_response());
            }
        },
        None => existing.quota_last_reset_at,
    };
    let quota_expires_at = match payload.quota_expires_at.as_deref() {
        Some(value) => match parse_optional_rfc3339_instant(value, "quota_expires_at") {
            Ok(value) => Some(value),
            Err(message) => {
                return Ok((
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": message })),
                )
                    .into_response());
            }
        },
        None => existing.quota_expires_at,
    };

    // Month-to-date spend is only meaningful next to the instant the month started,
    // so a reset re-derives it. Without a usage reader the stored figure stands.
    let synced_monthly_used_usd = match quota_last_reset_at {
        Some(quota_last_reset_at) if state.data().has_usage_reader() => Some(
            state
                .data()
                .summarize_provider_usage_since(
                    &provider_id,
                    u64::try_from(quota_last_reset_at.timestamp()).unwrap_or(0),
                )
                .await
                .map_err(data_layer_error)?
                .total_cost_usd,
        ),
        _ => existing.monthly_used_usd,
    };

    // `rpm_limit` is part of the historical request body and is deliberately
    // ignored: the per-key limit lives on the key rows, and a provider-level RPM
    // has no stored field to land in.
    let _ignored_rpm_limit = payload.rpm_limit;
    let updated = existing
        .clone()
        .with_billing_fields(
            Some(billing_type.clone()),
            payload.monthly_quota_usd,
            synced_monthly_used_usd,
            Some(payload.quota_reset_day),
            quota_last_reset_at,
            quota_expires_at,
        )
        .with_routing_fields(payload.provider_priority);
    let Some(updated) = state.update_provider_catalog_provider(&updated).await? else {
        return Ok(admin_provider_strategy_provider_not_found_response());
    };

    Ok(Json(json!({
        "message": "Provider billing config updated successfully",
        "provider": {
            "id": updated.id,
            "name": updated.name,
            "billing_type": billing_type,
            "provider_priority": updated.provider_priority,
        },
    }))
    .into_response())
}

/// `GET .../providers/{id}/stats?hours=N`.
///
/// The window is the caller's; `success_rate` is a ratio (not a percentage) and
/// the two money figures are rounded for display — `total_cost_usd` to four
/// decimals because a single cheap request is under a cent.
pub async fn build_provider_strategy_stats_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: String,
    hours: u64,
) -> Result<Response<Body>, ContractError> {
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let since_unix_secs = now_unix_secs.saturating_sub(hours.saturating_mul(3600));

    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(admin_provider_strategy_provider_not_found_response());
    };

    let summary = state
        .data()
        .summarize_provider_usage_since(&provider_id, since_unix_secs)
        .await
        .map_err(data_layer_error)?;
    let monthly_used_usd = provider.monthly_used_usd.unwrap_or(0.0);
    let quota_remaining_usd = provider
        .monthly_quota_usd
        .map(|value| value - monthly_used_usd);
    let success_rate = if summary.total_requests > 0 {
        summary.successful_requests as f64 / summary.total_requests as f64
    } else {
        0.0
    };

    Ok(Json(json!({
        "provider_id": provider_id,
        "provider_name": provider.name,
        "period_hours": hours,
        "billing_info": {
            "billing_type": provider.billing_type,
            "monthly_quota_usd": provider.monthly_quota_usd,
            "monthly_used_usd": monthly_used_usd,
            "quota_remaining_usd": quota_remaining_usd,
            "quota_expires_at": rfc3339_utc_opt(provider.quota_expires_at),
        },
        "usage_stats": {
            "total_requests": summary.total_requests,
            "successful_requests": summary.successful_requests,
            "failed_requests": summary.failed_requests,
            "success_rate": success_rate,
            "avg_response_time_ms": (summary.avg_response_time_ms * 100.0).round() / 100.0,
            "total_cost_usd": (summary.total_cost_usd * 10_000.0).round() / 10_000.0,
        },
    }))
    .into_response())
}

/// `DELETE .../providers/{id}/quota` — the operator override.
///
/// Refuses anything that is not `monthly_quota`: a `pay_as_you_go` provider's
/// `monthly_used_usd` is a record, not a budget, and zeroing it would lose the
/// only trace of what was spent.
pub async fn build_provider_strategy_reset_quota_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: String,
) -> Result<Response<Body>, ContractError> {
    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(admin_provider_strategy_provider_not_found_response());
    };

    if provider.billing_type.as_deref() != Some("monthly_quota") {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "Only monthly quota providers can be reset" })),
        )
            .into_response());
    }

    let previous_used = provider.monthly_used_usd.unwrap_or(0.0);
    let mut updated = provider.clone();
    updated.monthly_used_usd = Some(0.0);
    let Some(updated) = state.update_provider_catalog_provider(&updated).await? else {
        return Ok(admin_provider_strategy_provider_not_found_response());
    };

    Ok(Json(json!({
        "message": "Provider quota reset successfully",
        "provider_name": updated.name,
        "previous_used": previous_used,
        "current_used": 0.0,
    }))
    .into_response())
}

fn admin_provider_strategy_provider_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "Provider not found" })),
    )
        .into_response()
}
