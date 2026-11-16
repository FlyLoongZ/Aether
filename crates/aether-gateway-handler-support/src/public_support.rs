//! What the public support lane answers when no Rust handler exists for a route.
//!
//! A request classified onto the public support surface with no local handler
//! gets a 501 whose body names the route class, but only where
//! [`should_expose_internal_metadata`] allows it. On the anonymous and
//! auth-failure paths the body keeps `request_path` and nothing else, so probing
//! cannot map the internal route vocabulary.
//!
//! The body, status and exposure rule match
//! [`crate::admin_proxy::build_unhandled_admin_proxy_response`]; only the
//! `detail` sentence differs, so both lanes call one shared builder here.

use crate::internal_metadata::should_expose_internal_metadata;
use crate::GatewayPublicRequestContext;
use aether_gateway_control::GatewayControlDecision;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{Map, Value};

/// The public support lane's "no local handler" body.
/// Shape, status and exposure rule match
/// [`crate::admin_proxy::build_unhandled_admin_proxy_response`]; only the
/// `detail` sentence differs.
pub fn build_unhandled_public_support_response(
    request_context: &GatewayPublicRequestContext,
) -> Response<Body> {
    build_unhandled_route_response(
        Some(
            request_context
                .control_decision
                .as_ref()
                .expect("public support response requires control decision"),
        ),
        &request_context.request_path,
        "public support route not implemented in rust frontdoor",
    )
}

/// The unhandled-route body both lanes answer with.
/// `detail` is the one string the two lanes spell differently;
/// `control_decision` is an `Option` because what "no decision" means belongs
/// to the caller, not here.
pub(crate) fn build_unhandled_route_response(
    control_decision: Option<&GatewayControlDecision>,
    request_path: &str,
    detail: &str,
) -> Response<Body> {
    let mut payload = Map::new();
    payload.insert("detail".to_string(), Value::String(detail.to_string()));
    if should_expose_internal_metadata(control_decision, http::StatusCode::NOT_IMPLEMENTED) {
        payload.insert(
            "route_family".to_string(),
            taxonomy_field(control_decision.and_then(|decision| decision.route_family.as_deref())),
        );
        payload.insert(
            "route_kind".to_string(),
            taxonomy_field(control_decision.and_then(|decision| decision.route_kind.as_deref())),
        );
    }
    payload.insert(
        "request_path".to_string(),
        Value::String(request_path.to_string()),
    );
    (
        http::StatusCode::NOT_IMPLEMENTED,
        Json(Value::Object(payload)),
    )
        .into_response()
}

/// A route-taxonomy key that is present-but-`null` when the decision did not
/// classify it, so an authenticated caller can tell "not classified" from
/// "field withheld".
fn taxonomy_field(value: Option<&str>) -> Value {
    value.map_or(Value::Null, |value| Value::String(value.to_string()))
}

#[cfg(test)]
mod tests {
    use super::build_unhandled_public_support_response;
    use crate::admin_proxy::build_unhandled_admin_proxy_response;
    use crate::GatewayPublicRequestContext;
    use aether_gateway_control::{GatewayControlAuthContext, GatewayControlDecision};
    use axum::{
        body::{to_bytes, Body},
        http,
        response::Response,
    };

    const ROUTE: &str = "/api/public/support/brand-new";

    fn context(authenticated: bool) -> GatewayPublicRequestContext {
        let mut decision = GatewayControlDecision::synthetic(
            ROUTE,
            Some("public_support".to_string()),
            Some("public_support_family".to_string()),
            Some("public_support_kind".to_string()),
            Some("public_support:brand_new".to_string()),
        );
        if authenticated {
            decision.auth_context = Some(GatewayControlAuthContext {
                user_id: "user-1".to_string(),
                api_key_id: "key-1".to_string(),
                username: None,
                api_key_name: None,
                balance_remaining: None,
                access_allowed: true,
                user_rate_limit: None,
                api_key_rate_limit: None,
                api_key_is_standalone: false,
                admin_bypass_limits: false,
                local_rejection: None,
                allowed_models: None,
                ip_rules: None,
                verified_api_key_hash: None,
            });
        }
        GatewayPublicRequestContext::from_request_parts(
            "trace-1",
            &http::Method::POST,
            &ROUTE.parse().expect("test route should parse as a URI"),
            &http::HeaderMap::new(),
            Some(decision),
        )
    }

    /// Both lanes, so the shared body cannot be changed for one and not the other.
    fn both_lanes(authenticated: bool) -> [(&'static str, Response<Body>); 2] {
        let request_context = context(authenticated);
        [
            (
                "public support route not implemented in rust frontdoor",
                build_unhandled_public_support_response(&request_context),
            ),
            (
                "admin proxy route not implemented in rust frontdoor",
                build_unhandled_admin_proxy_response(&request_context),
            ),
        ]
    }

    async fn body_json(response: Response<Body>) -> serde_json::Value {
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("response body should be readable");
        serde_json::from_slice(&bytes).expect("unhandled-route body should be JSON")
    }

    #[tokio::test]
    async fn anonymous_unhandled_routes_keep_only_detail_and_request_path() {
        for (detail, response) in both_lanes(false) {
            assert_eq!(response.status(), http::StatusCode::NOT_IMPLEMENTED);
            let body = body_json(response).await;
            assert_eq!(body["detail"], serde_json::json!(detail));
            assert_eq!(body["request_path"], serde_json::json!(ROUTE));
            // The real risk this test guards: an anonymous prober must not learn
            // the route taxonomy from the body.
            assert!(body.get("route_family").is_none(), "body: {body}");
            assert!(body.get("route_kind").is_none(), "body: {body}");
        }
    }

    #[tokio::test]
    async fn authenticated_unhandled_routes_expose_the_route_taxonomy() {
        for (detail, response) in both_lanes(true) {
            let body = body_json(response).await;
            assert_eq!(body["detail"], serde_json::json!(detail));
            assert_eq!(
                body["route_family"],
                serde_json::json!("public_support_family")
            );
            assert_eq!(body["route_kind"], serde_json::json!("public_support_kind"));
            assert_eq!(body["request_path"], serde_json::json!(ROUTE));
        }
    }
}
