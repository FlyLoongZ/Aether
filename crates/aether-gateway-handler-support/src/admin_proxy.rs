//! Operator-facing response bodies for the admin proxy lanes.
//!
//! These four builders are the whole of what an admin request sees when the
//! Rust front door has no local handler for it: not-implemented, auth-required,
//! route-not-found, and the two cache/diagnostic header rules. They are pure
//! shape — the audit trail those responses also carry is the app's
//! (`attach_admin_audit_response` there), because the audit writer is host
//! state.

use crate::internal_metadata::should_expose_internal_metadata;
use crate::GatewayPublicRequestContext;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Map, Value};

pub fn build_unhandled_admin_proxy_response(
    request_context: &GatewayPublicRequestContext,
) -> Response<Body> {
    let decision = request_context.control_decision.as_ref();
    let mut payload = Map::new();
    payload.insert(
        "detail".to_string(),
        Value::String("admin proxy route not implemented in rust frontdoor".to_string()),
    );
    if should_expose_internal_metadata(decision, http::StatusCode::NOT_IMPLEMENTED) {
        payload.insert(
            "route_family".to_string(),
            decision
                .and_then(|value| value.route_family.as_deref())
                .map_or(Value::Null, |value| Value::String(value.to_string())),
        );
        payload.insert(
            "route_kind".to_string(),
            decision
                .and_then(|value| value.route_kind.as_deref())
                .map_or(Value::Null, |value| Value::String(value.to_string())),
        );
    }
    payload.insert(
        "request_path".to_string(),
        Value::String(request_context.request_path.clone()),
    );
    (
        http::StatusCode::NOT_IMPLEMENTED,
        Json(Value::Object(payload)),
    )
        .into_response()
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
