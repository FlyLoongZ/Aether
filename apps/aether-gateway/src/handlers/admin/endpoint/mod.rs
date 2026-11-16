//! `/api/admin/endpoints/**` — a shim over `aether-admin-endpoint`.
//!
//! The family's 1,242 lines across 8 files moved out of this directory when the
//! crate was created: the dispatcher, the nine `endpoints_health` route kinds,
//! the two `endpoints_rpm` ones, the three path parsers and the six payload
//! builders. What is left here is the part that has to know about *this* process:
//!
//! * [`host`] — `impl EndpointHost for AppState` (seven methods, see that file);
//! * the two wrappers below, which are the only names anything outside this
//!   directory still spells;
//! * `handlers/admin/request/endpoint.rs`, emptied in the same change: its six
//!   `impl AppState` forwards spelled `state.build_admin_*_payload(..)` for the
//!   routes that just moved, so they had no caller left.
//!
//! # Why only two things cross this shim
//!
//! `handlers/admin/mod.rs` re-exports
//! [`build_admin_endpoint_health_status_payload`] (the `/api/admin/users/me`
//! dashboard renders the same api-format status list, through
//! `crate::admin_api`), and `handlers/admin/routes.rs` calls
//! [`maybe_build_local_admin_endpoints_response`]. Those are the only two names
//! anything outside this directory still spells. The other five builders lost
//! their app-side spelling in the same change — `pub(super) use` items whose only
//! readers were the moving files — and the crate exports them directly for
//! whoever needs them next.
//!
//! Both wrappers exist rather than a bare `pub(crate) use` so the error type
//! changes exactly once, at the boundary: the crate answers
//! [`ContractError`](aether_contracts::ContractError) and this file converts it,
//! which is what keeps a `Client { status }` a client error all the way to the
//! response.

mod host;

use crate::admin_api::{AdminAppState, AdminRouteRequest, AdminRouteResult};
use crate::GatewayError;

/// The per-api-format status list `/api/admin/endpoints/health/status` renders.
///
/// Re-exported as a function-ish wrapper (not a `use`) because three call sites
/// outside this family name it: the status route, `crate::admin_api` and the
/// `/users/me` dashboard.
pub(crate) async fn build_admin_endpoint_health_status_payload(
    state: &AdminAppState<'_>,
    lookback_hours: u64,
) -> Option<serde_json::Value> {
    aether_admin_endpoint::build_admin_endpoint_health_status_payload(state, lookback_hours).await
}

/// Dispatch one `/api/admin/endpoints/**` request.
///
/// `None` means "not mine"; `handlers/admin/routes.rs` answers `404` for it.
pub(super) async fn maybe_build_local_admin_endpoints_response(
    request: AdminRouteRequest<'_>,
) -> AdminRouteResult {
    aether_admin_endpoint::maybe_build_local_admin_endpoints_response(request)
        .await
        .map_err(GatewayError::from)
}
