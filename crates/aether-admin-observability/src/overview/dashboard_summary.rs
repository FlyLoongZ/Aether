use crate::host::ObservabilityHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_admin_values::observability::analytics::{
    dashboard_summary_value, parse_dashboard_query,
};
use aether_contracts::ContractError;
use axum::{
    body::Body,
    http::{header, StatusCode},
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
            "dashboard statistics are unavailable",
        ));
    }
    let snapshot = match tokio::time::timeout(
        std::time::Duration::from_secs(5),
        state.data().query_dashboard_summary(&query),
    )
    .await
    {
        Ok(Ok(snapshot)) => snapshot,
        Ok(Err(error)) => return Err(crate::data_layer_error(error)),
        Err(_) => {
            return Ok(super::error(
                StatusCode::GATEWAY_TIMEOUT,
                "dashboard statistics exceeded their time budget",
            ))
        }
    };
    let mut value = dashboard_summary_value(&snapshot);
    value["concurrency"] = state.today_concurrency(&query.timezone)?;
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(value)).into_response())
}
