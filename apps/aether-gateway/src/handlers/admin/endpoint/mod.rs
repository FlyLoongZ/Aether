//! `/api/admin/endpoints/**`: a shim over `aether-domain-endpoint`.
//!
//! [`host`] is `impl EndpointHost for AppState`.
//!
//! Two names cross this shim. `handlers/admin/mod.rs` re-exports
//! [`build_admin_endpoint_health_status_payload`], which the `/api/admin/users/me`
//! dashboard renders through `crate::admin_api`, and `handlers/admin/routes.rs` calls
//! [`maybe_build_local_admin_endpoints_response`]. Both are wrappers rather than a bare
//! `pub(crate) use` so the error type changes exactly once, at the boundary: the crate
//! answers [`ContractError`](aether_contracts::ContractError), and this file's
//! conversion keeps a `Client { status }` a client error.

mod host;

use crate::admin_api::{AdminRouteRequest, AdminRouteResult};
use crate::GatewayError;

/// Dispatch one `/api/admin/endpoints/**` request.
///
/// `None` means "not mine"; `handlers/admin/routes.rs` answers `404` for it.
pub(super) async fn maybe_build_local_admin_endpoints_response(
    request: AdminRouteRequest<'_>,
) -> AdminRouteResult {
    aether_domain_endpoint::maybe_build_local_admin_endpoints_response(request)
        .await
        .map_err(GatewayError::from)
}
