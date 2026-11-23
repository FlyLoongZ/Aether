use super::snapshot::build_admin_monitoring_provider_name_by_id_and_keys;
use crate::host::ObservabilityHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_domain_values::observability::monitoring::{
    admin_monitoring_bad_request_response, build_admin_monitoring_circuit_history_items,
    build_admin_monitoring_circuit_history_payload_response,
    parse_admin_monitoring_circuit_history_limit,
};
use aether_contracts::ContractError;
use axum::{body::Body, response::Response};

pub async fn build_admin_monitoring_resilience_circuit_history_response<
    H: ObservabilityHost + ?Sized,
>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let limit = match parse_admin_monitoring_circuit_history_limit(
        request_context.request_query_string.as_deref(),
    ) {
        Ok(value) => value,
        Err(detail) => return Ok(admin_monitoring_bad_request_response(detail)),
    };

    let (provider_name_by_id, keys) =
        build_admin_monitoring_provider_name_by_id_and_keys(state).await?;
    let items = build_admin_monitoring_circuit_history_items(&keys, &provider_name_by_id, limit);
    Ok(build_admin_monitoring_circuit_history_payload_response(
        items,
    ))
}
