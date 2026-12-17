use super::route_filters::{
    admin_monitoring_escape_like_pattern, parse_admin_monitoring_days,
    parse_admin_monitoring_event_type_filter, parse_admin_monitoring_hours,
    parse_admin_monitoring_limit, parse_admin_monitoring_offset,
    parse_admin_monitoring_username_filter,
};
use crate::host::ObservabilityHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use aether_domain_values::observability::monitoring::{
    admin_monitoring_bad_request_response, build_admin_monitoring_audit_logs_payload_response,
    build_admin_monitoring_suspicious_activities_payload_response,
};
use axum::{body::Body, response::Response};

pub async fn build_admin_monitoring_audit_logs_response<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let query = request_context.request_query_string.as_deref();
    let username = parse_admin_monitoring_username_filter(query);
    let event_type = parse_admin_monitoring_event_type_filter(query);
    let limit = match parse_admin_monitoring_limit(query) {
        Ok(value) => value,
        Err(detail) => return Ok(admin_monitoring_bad_request_response(detail)),
    };
    let offset = match parse_admin_monitoring_offset(query) {
        Ok(value) => value,
        Err(detail) => return Ok(admin_monitoring_bad_request_response(detail)),
    };
    let days = match parse_admin_monitoring_days(query) {
        Ok(value) => value,
        Err(detail) => return Ok(admin_monitoring_bad_request_response(detail)),
    };

    let cutoff_time = chrono::Utc::now() - chrono::Duration::days(days);
    let username_pattern = username
        .as_deref()
        .map(admin_monitoring_escape_like_pattern)
        .map(|value| format!("%{value}%"));

    let (items, total) = state
        .list_admin_audit_logs(
            cutoff_time,
            username_pattern.as_deref(),
            event_type.as_deref(),
            limit,
            offset,
        )
        .await?;

    Ok(build_admin_monitoring_audit_logs_payload_response(
        items, total, limit, offset, username, event_type, days,
    ))
}

pub async fn build_admin_monitoring_suspicious_activities_response<
    H: ObservabilityHost + ?Sized,
>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let query = request_context.request_query_string.as_deref();
    let hours = match parse_admin_monitoring_hours(query) {
        Ok(value) => value,
        Err(detail) => return Ok(admin_monitoring_bad_request_response(detail)),
    };

    let cutoff_time = chrono::Utc::now() - chrono::Duration::hours(hours);
    let activities = state.list_admin_suspicious_activities(cutoff_time).await?;

    Ok(build_admin_monitoring_suspicious_activities_payload_response(activities, hours))
}
