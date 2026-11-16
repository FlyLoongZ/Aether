//! The family's dispatch order.
//!
//! Four route groups, tried in the order the app has always tried them. The order
//! is load-bearing: each step answers `Ok(None)` when the route is not its own, so
//! an interleaving that changed would change which group wins a path the control
//! plane classified into two families.

use aether_admin_api::{AdminRouteRequest, AdminRouteResult};
use aether_contracts::ContractError;

use crate::host::AuthHost;
use crate::{api_keys, ldap, oauth_routes, security};

pub async fn maybe_build_local_admin_auth_response<H: AuthHost + ?Sized>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult<ContractError> {
    if let Some(response) = security::maybe_build_local_admin_security_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = api_keys::maybe_build_local_admin_api_keys_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = ldap::maybe_build_local_admin_ldap_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = oauth_routes::maybe_build_local_admin_oauth_response(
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
