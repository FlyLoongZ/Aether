#![allow(clippy::items_after_test_module)]
//! Operator-facing response bodies for the admin proxy lanes.
//!
//! These four builders are the whole of what an admin request sees when the
//! Rust front door has no local handler for it: not-implemented, auth-required,
//! route-not-found, and the two cache/diagnostic header rules. They are pure
//! shape — the audit trail those responses also carry is the app's
//! (`attach_admin_audit_response` there), because the audit writer is host
//! state.

use crate::public_support::build_unhandled_route_response;
use crate::GatewayPublicRequestContext;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// The admin proxy lane's "no local handler" body.
///
/// Same four keys, same status and same exposure rule as the public support
/// lane's [`crate::public_support::build_unhandled_public_support_response`] —
/// only the `detail` sentence differs. Both come from
/// `crate::public_support::build_unhandled_route_response`, so the two lanes
/// cannot drift apart on which fields an unauthenticated caller may see.
pub fn build_unhandled_admin_proxy_response(
    request_context: &GatewayPublicRequestContext,
) -> Response<Body> {
    build_unhandled_route_response(
        request_context.control_decision.as_ref(),
        &request_context.request_path,
        "admin proxy route not implemented in rust frontdoor",
    )
}

pub fn build_admin_proxy_auth_required_response(
    request_context: &GatewayPublicRequestContext,
) -> Response<Body> {
    (
        http::StatusCode::UNAUTHORIZED,
        Json(json!({
            "detail": "admin authentication required",
            "request_path": request_context.request_path,
        })),
    )
        .into_response()
}

pub fn build_admin_route_not_found_response(
    request_context: &GatewayPublicRequestContext,
) -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({
            "detail": "admin route not found",
            "request_path": request_context.request_path,
        })),
    )
        .into_response()
}

pub fn mark_sensitive_admin_response_no_store(mut response: Response<Body>) -> Response<Body> {
    response.headers_mut().insert(
        http::header::CACHE_CONTROL,
        http::HeaderValue::from_static("no-store"),
    );
    response.headers_mut().insert(
        http::header::PRAGMA,
        http::HeaderValue::from_static("no-cache"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::mark_sensitive_admin_response_no_store;
    use axum::{http, response::IntoResponse, Json};

    #[test]
    fn plaintext_admin_secret_responses_are_never_cacheable() {
        let response = mark_sensitive_admin_response_no_store(
            Json(serde_json::json!({ "key": "secret" })).into_response(),
        );

        assert_eq!(
            response.headers().get(http::header::CACHE_CONTROL),
            Some(&http::HeaderValue::from_static("no-store"))
        );
        assert_eq!(
            response.headers().get(http::header::PRAGMA),
            Some(&http::HeaderValue::from_static("no-cache"))
        );
    }
}

/// The admin proxy error envelope: `{"error": {"type", "message", "details"?}}`.
///
/// Five admin families and 17 app call sites spell this shape, and the system
/// family needs it too. It is 20 lines of pure JSON with no host state, so it
/// lives here rather than being reached through a host trait or copied.
pub fn build_proxy_error_response(
    status: axum::http::StatusCode,
    error_type: &str,
    message: impl Into<String>,
    details: Option<serde_json::Value>,
) -> axum::response::Response<axum::body::Body> {
    use axum::response::IntoResponse as _;
    let message = message.into();
    let mut error = serde_json::Map::new();
    error.insert("type".to_string(), serde_json::json!(error_type));
    error.insert("message".to_string(), serde_json::json!(message));
    if let Some(details) = details {
        error.insert("details".to_string(), details);
    }
    (
        status,
        axum::Json(serde_json::json!({ "error": serde_json::Value::Object(error) })),
    )
        .into_response()
}
