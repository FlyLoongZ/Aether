//! The LDAP module config routes: `/api/admin/ldap/config` and
//! `/api/admin/ldap/test`.
//!
//! The config record itself is the data layer's; what is here is the validation
//! (`aether-system-config` owns the rules and this module applies them in the
//! order the console expects), the bind-password envelope handling, and the one
//! probe that actually opens a socket.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

mod builders;
mod routes;
mod shared;

use crate::host::AuthHost;

pub use self::shared::ADMIN_LDAP_TEST_FAILURE_MESSAGE;

pub(crate) async fn maybe_build_local_admin_ldap_response<H: AuthHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    routes::maybe_build_local_admin_ldap_response(state, request_context, request_body).await
}
