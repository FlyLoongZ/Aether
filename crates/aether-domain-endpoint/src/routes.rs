//! The endpoint family's dispatcher: `/api/admin/endpoints/**`.
//!
//! Four prefixes are tried in this order, because the order is the routing:
//! `health/**` and `rpm/**` here, then the provider family's `keys/**` and the
//! endpoint routes. The prefixes are disjoint, so this is a hand-off rather than a
//! contest: the two crate-owned prefixes answer `None` for anything that is not
//! theirs and the provider family gets the rest. That is why
//! [`crate::EndpointHost`] requires `ProviderHost`.
//!
//! `None` means "not mine"; `handlers/admin/routes.rs` answers `404` for it.

use aether_admin_api::{AdminRouteRequest, AdminRouteResult};

use crate::{health, host::EndpointHost, rpm};

/// Dispatch one `/api/admin/endpoints/**` request.
pub async fn maybe_build_local_admin_endpoints_response<H: EndpointHost + ?Sized>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult {
    if let Some(response) = health::maybe_build_local_admin_endpoints_health_response(
        &request.state(),
        &request.request_context(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = rpm::maybe_build_local_admin_endpoints_rpm_response(
        &request.state(),
        &request.request_context(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) =
        aether_domain_provider::endpoint_keys::maybe_build_local_admin_endpoints_keys_response(
            &request.state(),
            &request.request_context(),
            request.request_body(),
        )
        .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) =
        aether_domain_provider::endpoints_admin::maybe_build_local_admin_endpoints_routes_response(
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
