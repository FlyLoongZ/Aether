//! The admin proxy error envelope.
//!
//! The shape lives in `aether-gateway-handler-support::admin_proxy` next to the
//! other admin proxy response builders; this module re-exports it so the family
//! keeps one import path and the envelope has exactly one definition.

pub use aether_gateway_handler_support::admin_proxy::build_proxy_error_response;

#[cfg(test)]
mod tests {
    use aether_gateway_handler_support::admin_proxy::build_proxy_error_response;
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
