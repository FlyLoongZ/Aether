use crate::host::BillingHost;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{body::Body, response::Response};

pub mod mutations;
mod reads;
mod routes;
mod shared;

pub(crate) async fn maybe_build_local_admin_wallets_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    routes::maybe_build_local_admin_wallets_routes_response(state, request_context, request_body)
        .await
}
