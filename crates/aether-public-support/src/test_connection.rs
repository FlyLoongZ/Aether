//! `GET /v1/test-connection`: the admin-only provider connection probe.

use axum::{body::Body, http, response::Response};

use aether_domain_users::can_write_admin_console;
use aether_gateway_control::{GatewayControlDecision, PublicRequestContext};
use aether_public_auth::auth_session::resolve_authenticated_local_user;
use aether_public_auth::build_auth_error_response;

use crate::host::SupportHost;

#[path = "test_connection/route.rs"]
mod test_connection_route;
#[path = "test_connection/shared.rs"]
mod test_connection_shared;
#[path = "test_connection/target.rs"]
mod test_connection_target;

pub async fn maybe_build_local_test_connection_response<H>(
    state: &H,
    request_context: &PublicRequestContext<GatewayControlDecision>,
    headers: &http::HeaderMap,
) -> Option<Response<Body>>
where
    H: SupportHost,
{
    if request_context.request_path != "/v1/test-connection" {
        return None;
    }
    let auth = match resolve_authenticated_local_user(state, request_context, headers).await {
        Ok(value) => value,
        Err(response) => return Some(response.into()),
    };
    if !can_write_admin_console(&auth.user.role) {
        return Some(build_auth_error_response(
            http::StatusCode::FORBIDDEN,
            "仅管理员可以测试供应商连接",
            false,
        ));
    }
    test_connection_route::maybe_build_local_test_connection_route_response(state, request_context)
        .await
}
