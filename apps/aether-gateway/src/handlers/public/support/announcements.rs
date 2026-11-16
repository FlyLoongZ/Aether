//! Shim onto `aether-public-support`'s `announcements` module.
//!
//! This module keeps the `support_announcements::…` paths `support.rs` and
//! `handlers/admin/announcements.rs` already spell, one name per route family.
//!
//! `maybe_build_local_admin_announcements_response` is a wrapper rather than a
//! re-export: the crate answers `ContractError` and that caller returns the app's
//! `AdminRouteResult = Result<_, GatewayError>` directly, so
//! `impl From<ContractError> for GatewayError` has to be applied here. The other two
//! names cross as plain re-exports. `impl SupportHost for AppState` lives one level up
//! in `support/monitoring/host.rs`, because the crate is one host for all three blocks
//! it moved.

use axum::body::Body;
use axum::http::Response;

use crate::control::GatewayPublicRequestContext;
use crate::{AppState, GatewayError};

/// The `announcements_manage` dispatcher, in the app's error type.
pub(crate) async fn maybe_build_local_admin_announcements_response(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Option<Response<Body>>, GatewayError> {
    aether_public_support::announcements::maybe_build_local_admin_announcements_response(
        state,
        request_context,
        request_body,
    )
    .await
    .map_err(GatewayError::from)
}

pub(crate) use aether_public_support::announcements::{
    maybe_build_local_announcement_user_response, maybe_build_local_public_announcements_response,
};
