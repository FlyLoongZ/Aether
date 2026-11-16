//! The admin proxy error envelope.
//!
//! `apps/aether-gateway/src/handlers/admin/shared/proxy_errors.rs` owns this shape
//! and 33 app call sites across five families use it. It is 20 lines of pure JSON
//! with no host state, so it is copied here rather than reached through the host —
//! but that means **a change to the envelope in the app has to reach both copies**.
//! The right long-term home is `aether-gateway-handler-support::admin_proxy`, next
//! to the four response builders that already live there; that crate cannot be
//! extended from this extraction.

use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// A `{"error": {"type", "message", "details"?}}` response.
pub fn build_proxy_error_response(
    status: http::StatusCode,
    error_type: &str,
    message: impl Into<String>,
    details: Option<serde_json::Value>,
) -> Response<Body> {
    let message = message.into();
    let mut error = serde_json::Map::new();
    error.insert("type".to_string(), json!(error_type));
    error.insert("message".to_string(), json!(message));
    if let Some(details) = details {
        error.insert("details".to_string(), details);
    }
    (
        status,
        Json(json!({ "error": serde_json::Value::Object(error) })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::build_proxy_error_response;
    use axum::http;
    use serde_json::json;

    #[tokio::test]
    async fn the_envelope_carries_type_message_and_optional_details() {
        let response = build_proxy_error_response(
            http::StatusCode::BAD_REQUEST,
            "invalid_request",
            "请求数据验证失败",
            Some(json!({ "field": "name" })),
        );

        assert_eq!(response.status(), http::StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(response.into_body(), 8192)
            .await
            .expect("error body should read");
        let payload: serde_json::Value =
            serde_json::from_slice(&body).expect("error body should be json");
        assert_eq!(payload["error"]["type"], "invalid_request");
        assert_eq!(payload["error"]["message"], "请求数据验证失败");
        assert_eq!(payload["error"]["details"]["field"], "name");
    }

    #[tokio::test]
    async fn details_are_omitted_when_absent() {
        let response = build_proxy_error_response(
            http::StatusCode::NOT_FOUND,
            "not_found",
            "配置项不存在",
            None,
        );
        let body = axum::body::to_bytes(response.into_body(), 8192)
            .await
            .expect("error body should read");
        let payload: serde_json::Value =
            serde_json::from_slice(&body).expect("error body should be json");
        assert!(payload["error"].get("details").is_none());
    }
}
