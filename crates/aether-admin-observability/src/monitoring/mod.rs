use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{body::Body, response::Response};

mod activity;
mod cache;
mod cache_affinity;
mod cache_affinity_reads;
mod cache_config;
mod cache_identity;
mod cache_model_mapping;
mod cache_mutations;
pub mod cache_payloads;
mod cache_route_helpers;
mod cache_store;
mod cache_types;
mod resilience;
mod route_filters;
mod routes;
mod trace;
mod usage_helpers;

use crate::host::ObservabilityHost;

pub use self::resilience::overview_resilience_payload;

pub async fn maybe_build_local_admin_monitoring_response<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Option<Response<Body>>, ContractError> {
    routes::maybe_build_local_admin_monitoring_response(state, request_context).await
}
