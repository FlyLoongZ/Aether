//! Public-surface route classification policies.
//!
//! These answer "does this request belong to the public support surface" and
//! "must its body be buffered before local handling". They read only the control
//! decision, so they belong next to the decision itself rather than next to the
//! handlers that serve the routes.

use axum::body::Body;
use axum::http::Response;
use axum::response::IntoResponse;
use axum::Json;

use crate::control::GatewayPublicRequestContext;

pub(crate) fn build_unhandled_public_support_response(
    request_context: &GatewayPublicRequestContext,
) -> Response<Body> {
    let decision = request_context
        .control_decision
        .as_ref()
        .expect("public support response requires control decision");
    let mut payload = serde_json::Map::new();
    payload.insert(
        "detail".to_string(),
        serde_json::Value::String(
            "public support route not implemented in rust frontdoor".to_string(),
        ),
    );
    if crate::handlers::shared::should_expose_internal_metadata(
        Some(decision),
        http::StatusCode::NOT_IMPLEMENTED,
    ) {
        payload.insert(
            "route_family".to_string(),
            decision
                .route_family
                .as_deref()
                .map_or(serde_json::Value::Null, |value| {
                    serde_json::Value::String(value.to_string())
                }),
        );
        payload.insert(
            "route_kind".to_string(),
            decision
                .route_kind
                .as_deref()
                .map_or(serde_json::Value::Null, |value| {
                    serde_json::Value::String(value.to_string())
                }),
        );
    }
    payload.insert(
        "request_path".to_string(),
        serde_json::Value::String(request_context.request_path.clone()),
    );
    (
        http::StatusCode::NOT_IMPLEMENTED,
        Json(serde_json::Value::Object(payload)),
    )
        .into_response()
}

pub(crate) fn ai_public_local_requires_buffered_body(
    request_context: &GatewayPublicRequestContext,
) -> bool {
    request_context
        .control_decision
        .as_ref()
        .is_some_and(|decision| {
            decision.route_class.as_deref() == Some("ai_public")
                && request_context.request_method == http::Method::POST
                && ((decision.route_family.as_deref() == Some("claude")
                    && decision.route_kind.as_deref() == Some("count_tokens"))
                    || (decision.route_family.as_deref() == Some("openai")
                        && decision.route_kind.as_deref() == Some("embedding")
                        && request_context.request_path == "/v1/embeddings")
                    || (decision.route_family.as_deref() == Some("openai")
                        && decision.route_kind.as_deref() == Some("rerank")
                        && request_context.request_path == "/v1/rerank")
                    || (decision.route_family.as_deref() == Some("antigravity")
                        && decision.route_kind.as_deref() != Some("stream_generate_content")))
        })
}
