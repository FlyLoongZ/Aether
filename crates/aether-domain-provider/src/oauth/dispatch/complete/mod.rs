mod key;
mod provider;
mod shared;

use crate::oauth::host::ProviderOAuthHost;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

pub(super) async fn handle_admin_provider_oauth_complete_key<H: ProviderOAuthHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError> {
    key::handle_admin_provider_oauth_complete_key(state, request_context, request_body).await
}

pub(super) async fn handle_admin_provider_oauth_complete_provider<H: ProviderOAuthHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError> {
    provider::handle_admin_provider_oauth_complete_provider(state, request_context, request_body)
        .await
}
