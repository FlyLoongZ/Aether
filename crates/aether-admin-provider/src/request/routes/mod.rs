//! The provider family's one dispatcher, and the two route-kind dispatchers.
//!
//! `maybe_build_local_admin_provider_response` tries six families in a fixed order and returns the
//! first answer: `provider_oauth_manage`, `provider_models_manage`, `providers_manage`,
//! `provider_ops_manage`, `provider_query_manage`, `provider_strategy_manage`. The order matters,
//! because a family that answered `None` must not shadow a later one. It reads no state and
//! renders nothing; the `H: ProviderOAuthHost` bound is the strongest of the six callees'.
//!
//! `query` and `strategy` read the control-plane decision, check the route family and method, and
//! log or render their own rejection, none of which is app-only any more. The two `AppState` entry
//! points stay in the app as one-line forwarders, because `handlers/admin/provider/` names them.

pub mod query;
pub mod strategy;

use crate::crud;
use crate::models;
use crate::oauth::{self, host::ProviderOAuthHost};
use crate::ops;
use aether_admin_api::{AdminRouteRequest, AdminRouteResult};
use aether_contracts::ContractError;

/// The whole provider family, in the app's dispatch order.
///
/// `Ok(None)` means "no family claimed this request", which the caller renders as
/// "not an admin provider route" — the same answer as before the move.
pub async fn maybe_build_local_admin_provider_response<H: ProviderOAuthHost>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult<ContractError> {
    if let Some(response) = oauth::dispatch::maybe_build_local_admin_provider_oauth_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = models::maybe_build_local_admin_provider_models_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = crud::routes::maybe_build_local_admin_providers_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = ops::maybe_build_local_admin_provider_ops_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = query::maybe_build_local_admin_provider_query_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = strategy::maybe_build_local_admin_provider_strategy_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}
