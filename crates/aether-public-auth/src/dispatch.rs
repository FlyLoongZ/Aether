//! The `/api/auth/**` route dispatcher.
//!
//! Ten route kinds the control plane classifies as `public_support` + `auth`.
//! Everything the dispatcher knows is the path and the kind; the handlers own
//! the semantics.
//!
//! It stays below the gateway because the app's `support.rs` is now a thin
//! pass-through: the route-family decision itself
//! (`build_local_public_support_response`) is still the app's, because the other
//! nine families it fans out to are still there.

use aether_gateway_control::{GatewayControlDecision, PublicRequestContext};
use aether_gateway_handler_support::public_support::build_unhandled_public_support_response;
use axum::body::Body;
use axum::http;
use axum::response::Response;

use crate::auth_registration::{
    handle_auth_register, handle_auth_send_verification_code, handle_auth_verification_status,
    handle_auth_verify_email,
};
use crate::auth_session::{handle_auth_logout, handle_auth_me, handle_auth_refresh};
use crate::host::PublicAuthHost;
use crate::login::handle_auth_login;

/// Answer one `auth` route, or `None` when the request is not one.
pub async fn maybe_build_local_auth_response<H>(
    state: &H,
    request_context: &PublicRequestContext<GatewayControlDecision>,
    headers: &http::HeaderMap,
    client_ip: std::net::IpAddr,
    request_body: Option<&axum::body::Bytes>,
) -> Option<Response<Body>>
where
    H: PublicAuthHost,
{
    let decision = request_context.control_decision.as_ref()?;
    if decision.route_family.as_deref() != Some("auth") {
        return None;
    }

    match decision.route_kind.as_deref() {
        Some("send_verification_code")
            if request_context.request_path == "/api/auth/send-verification-code" =>
        {
            Some(handle_auth_send_verification_code(state, headers, client_ip, request_body).await)
        }
        Some("login") if request_context.request_path == "/api/auth/login" => {
            Some(handle_auth_login(state, request_context, headers, client_ip, request_body).await)
        }
        Some("register") if request_context.request_path == "/api/auth/register" => {
            Some(handle_auth_register(state, headers, client_ip, request_body).await)
        }
        Some("verify_email") if request_context.request_path == "/api/auth/verify-email" => {
            Some(handle_auth_verify_email(state, client_ip, request_body).await)
        }
        Some("verification_status")
            if request_context.request_path == "/api/auth/verification-status" =>
        {
            Some(handle_auth_verification_status(state, client_ip, request_body).await)
        }
        Some("me") if request_context.request_path == "/api/auth/me" => {
            Some(handle_auth_me(state, request_context, headers).await)
        }
        Some("refresh") if request_context.request_path == "/api/auth/refresh" => {
            Some(handle_auth_refresh(state, request_context, headers).await)
        }
        Some("logout") if request_context.request_path == "/api/auth/logout" => {
            Some(handle_auth_logout(state, request_context, headers).await)
        }
        _ => Some(build_unhandled_public_support_response(request_context)),
    }
}
