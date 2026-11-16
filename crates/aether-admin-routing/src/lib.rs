//! Admin routing family: routing groups, versions and provider bindings.
//!
//! Groups, versions and provider bindings under `/api/admin/routing/…`, answered only
//! for the control plane's `routing_profiles_manage` family; anything else is `None`
//! so the app's dispatcher tries the next family.
//! Nothing here selects a routing group or resolves a policy for a real request: that is
//! `aether-routing-core` and `aether-gateway-data::routing_selection`. The dry-run route calls
//! the same `aether-routing-core` functions as the request path, which is what makes its answer
//! trustworthy. Bootstrap (`ensure_system_default_routing_group`) stays in the app.
//! Errors are [`ContractError`]; the app's `From<ContractError>` reproduces every
//! status on the way out.

#![recursion_limit = "256"]

pub mod host;
mod payloads;
mod requests;
mod routes;
mod shared;

pub use host::RoutingHost;

use aether_admin_api::{AdminRouteRequest, AdminRouteResult};
use aether_contracts::ContractError;

/// Dispatch one admin request into the routing-profile family.
///
/// `None` means "not mine"; the caller tries the next family. The error is
/// [`ContractError`], which the app's shim converts once with `GatewayError::from`.
pub async fn maybe_build_local_admin_routing_response<H: RoutingHost + ?Sized>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult<ContractError> {
    routes::maybe_build_local_admin_routing_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await
}
