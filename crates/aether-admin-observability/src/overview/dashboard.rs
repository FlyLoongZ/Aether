use crate::host::ObservabilityHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_admin_values::observability::analytics::{dashboard_value, parse_dashboard_query};
use aether_contracts::ContractError;
use axum::{
    body::Body,
    http::{self, StatusCode},
    response::{IntoResponse, Response},
    Json,
};

pub async fn response<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let query = match parse_dashboard_query(context.query_string()) {
        Ok(query) => query,
        Err(detail) => return Ok(super::error(StatusCode::BAD_REQUEST, &detail)),
    };
    if !state.data().has_usage_reader() {
        return Ok(super::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "usage analytics is unavailable",
        ));
    }
    let snapshot = match tokio::time::timeout(
        std::time::Duration::from_secs(15),
        state.data().query_dashboard_analytics(&query),
    )
    .await
    {
        Ok(result) => result.map_err(crate::data_layer_error)?,
        Err(_) => {
            return Ok(super::error(
                StatusCode::GATEWAY_TIMEOUT,
                "dashboard query exceeded its time budget",
            ))
        }
    };
    let data = dashboard_value(&query, &snapshot).map_err(ContractError::Internal)?;
    Ok((
        [(http::header::CACHE_CONTROL, "private, no-store")],
        Json(data),
    )
        .into_response())
}

pub async fn total_response<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    use aether_data_contracts::repository::usage::UsageDashboardAnalyticsQuery;
    use aether_gateway_cache::overview_total::OverviewTotalRead;
    use serde_json::json;
    use std::time::{Duration, Instant};

    let query = match parse_dashboard_query(context.query_string()) {
        Ok(query) => query,
        Err(detail) => return Ok(super::error(StatusCode::BAD_REQUEST, &detail)),
    };
    if !state.data().has_usage_reader() {
        return Ok(super::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "usage analytics is unavailable",
        ));
    }
    let (cached, refresh) = state.overview_total_cache().read(Instant::now());
    if let Some(refresh) = refresh {
        // The refresh outlives the request, so it needs an owned data handle
        // rather than the borrowed one the handler holds.
        let data = state.data_state();
        // Lifetime boundaries do not depend on the viewer's timezone. Every
        // administrator shares one refresh, including after a page reload.
        tokio::spawn(async move {
            let query = UsageDashboardAnalyticsQuery {
                timezone: "UTC".into(),
            };
            let result = tokio::time::timeout(
                Duration::from_secs(185),
                data.query_dashboard_analytics(&query),
            )
            .await;
            let snapshot = match result {
                Ok(Ok(snapshot)) => Some(snapshot),
                Ok(Err(error)) => {
                    tracing::warn!(%error, "dashboard lifetime refresh failed");
                    None
                }
                Err(_) => {
                    tracing::warn!("dashboard lifetime refresh exceeded its time budget");
                    None
                }
            };
            refresh.finish(snapshot, Instant::now());
        });
    }
    let (status, body, retry_after) = match cached {
        OverviewTotalRead::Pending => {
            (StatusCode::ACCEPTED, json!({"status":"pending"}), Some("3"))
        }
        OverviewTotalRead::Failed => (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"status":"failed", "detail":"cumulative dashboard totals are temporarily unavailable; retry shortly"}),
            Some("10"),
        ),
        OverviewTotalRead::Ready { snapshot, stale } => {
            let mut value = dashboard_value(&query, &snapshot).map_err(ContractError::Internal)?;
            (
                StatusCode::OK,
                json!({
                    "status":"ready", "total": value["total"].take(),
                    "history_complete": snapshot.history_complete, "stale": stale,
                }),
                None,
            )
        }
    };
    let mut response = (
        status,
        [(http::header::CACHE_CONTROL, "private, no-store")],
        Json(body),
    )
        .into_response();
    if let Some(retry_after) = retry_after {
        response.headers_mut().insert(
            http::header::RETRY_AFTER,
            http::HeaderValue::from_static(retry_after),
        );
    }
    Ok(response)
}
