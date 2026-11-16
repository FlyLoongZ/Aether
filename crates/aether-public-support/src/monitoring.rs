//! The `monitoring_user` family: the caller's own audit log and its rate-limit
//! status.

use axum::{body::Body, http, response::Response};

use aether_gateway_control::{GatewayControlDecision, PublicRequestContext};
use aether_gateway_handler_support::public_support::build_unhandled_public_support_response;

use crate::host::SupportHost;

#[path = "monitoring/audit_logs.rs"]
mod user_monitoring_audit_logs;
#[path = "monitoring/rate_limit_status.rs"]
mod user_monitoring_rate_limit_status;

use self::user_monitoring_audit_logs::handle_user_audit_logs;
use self::user_monitoring_rate_limit_status::handle_user_rate_limit_status;

pub async fn maybe_build_local_user_monitoring_response<H>(
    state: &H,
    request_context: &PublicRequestContext<GatewayControlDecision>,
    headers: &http::HeaderMap,
) -> Option<Response<Body>>
where
    H: SupportHost,
{
    let decision = request_context.control_decision.as_ref()?;
    if decision.route_family.as_deref() != Some("monitoring_user") {
        return None;
    }

    match decision.route_kind.as_deref() {
        Some("audit_logs")
            if request_context.request_method == http::Method::GET
                && request_context.request_path == "/api/monitoring/my-audit-logs" =>
        {
            Some(handle_user_audit_logs(state, request_context, headers).await)
        }
        Some("rate_limit_status")
            if request_context.request_method == http::Method::GET
                && request_context.request_path == "/api/monitoring/rate-limit-status" =>
        {
            Some(handle_user_rate_limit_status(state, request_context, headers).await)
        }
        _ => Some(build_unhandled_public_support_response(request_context)),
    }
}
