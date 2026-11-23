use super::snapshot::build_admin_monitoring_resilience_snapshot;
use crate::host::ObservabilityHost;
use aether_admin_api::AdminAppState;
use aether_domain_values::observability::monitoring::build_admin_monitoring_resilience_status_payload_response;
use aether_contracts::ContractError;
use axum::{body::Body, response::Response};

pub async fn build_admin_monitoring_resilience_status_response<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<Response<Body>, ContractError> {
    let snapshot = build_admin_monitoring_resilience_snapshot(state).await?;

    Ok(build_admin_monitoring_resilience_status_payload_response(
        snapshot.timestamp,
        snapshot.health_score,
        snapshot.status,
        snapshot.error_statistics,
        snapshot.recent_errors,
        snapshot.recommendations,
    ))
}
