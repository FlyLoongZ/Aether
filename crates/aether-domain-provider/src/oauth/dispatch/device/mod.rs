mod authorize;
mod lease;
mod poll;
mod session;
mod xai;

use crate::oauth::host::ProviderOAuthHost;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

pub(super) async fn handle_admin_provider_oauth_device_authorize<H: ProviderOAuthHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError> {
    authorize::handle_admin_provider_oauth_device_authorize(state, request_context, request_body)
        .await
}

pub(super) async fn handle_admin_provider_oauth_device_poll<H: ProviderOAuthHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError> {
    poll::handle_admin_provider_oauth_device_poll(state, request_context, request_body).await
}
