//! The AI public family's home in the app: the re-export and the envelope tests.
//!
//! `aether-public-catalog::ai_public` owns the code. The re-export keeps
//! `route_dispatch.rs` on `handlers::public::maybe_build_local_ai_public_response`;
//! it is a `use`, not a wrapper, because the entry point is generic over the host.
//!
//! The stateless-policy tests are the one part that cannot leave the binary: each
//! asserts the *rejection envelope* (trace header, `{"error":{"message":…}}` body,
//! the Claude framing alternative), which the app builds and the crate asks for
//! through `CatalogHost::local_http_error_response`. A crate test has no
//! `CatalogHost`, because the only implementor is `AppState`.

pub(crate) use aether_public_catalog::ai_public::maybe_build_local_ai_public_response;

#[cfg(test)]
mod tests {
    use aether_public_catalog::ai_public::maybe_build_stateless_policy_rejection;
    use axum::body::{to_bytes, Bytes};
    use axum::http::{HeaderMap, Method, StatusCode};

    use crate::control::{GatewayControlDecision, GatewayPublicRequestContext};
    use crate::AppState;

    fn stateless_policy_context(path: &str) -> GatewayPublicRequestContext {
        let decision = GatewayControlDecision::synthetic(
            path,
            Some("ai_public".to_string()),
            Some("openai".to_string()),
            Some("responses".to_string()),
            Some("openai:responses".to_string()),
        );
        GatewayPublicRequestContext::from_request_parts(
            "trace-stateless-policy",
            &Method::POST,
            &path.parse().expect("path should parse"),
            &HeaderMap::new(),
            Some(decision),
        )
    }

    async fn stateless_policy_error_message(body: &str) -> String {
        let context = stateless_policy_context("/v1/responses");
        let state = AppState::new().expect("state should build");
        let response = maybe_build_stateless_policy_rejection(
            &state,
            &context,
            Some(&Bytes::copy_from_slice(body.as_bytes())),
        )
        .expect("request should be rejected");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("error body should read");
        let payload: serde_json::Value =
            serde_json::from_slice(&body).expect("error body should be JSON");
        payload["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .to_string()
    }

    #[tokio::test]
    async fn stateless_policy_rejects_a_malformed_previous_response_id() {
        // The WebSocket surface always rejected these; HTTP forwarded them upstream.
        for (body, expected) in [
            (
                r#"{"previous_response_id":""}"#,
                "previous_response_id must not be empty",
            ),
            (
                r#"{"previous_response_id":"   "}"#,
                "previous_response_id must not be empty",
            ),
            (
                r#"{"previous_response_id":123}"#,
                "previous_response_id must be a string",
            ),
        ] {
            let message = stateless_policy_error_message(body).await;
            assert_eq!(message, expected, "body: {body}");
        }

        let oversized = format!(
            r#"{{"previous_response_id":"{}"}}"#,
            "x".repeat(aether_ai_formats::MAX_PREVIOUS_RESPONSE_ID_BYTES + 1)
        );
        let message = stateless_policy_error_message(&oversized).await;
        assert_eq!(message, "previous_response_id is too long");

        // A well-formed value still reaches the upstream untouched.
        let state = AppState::new().expect("state should build");
        assert!(maybe_build_stateless_policy_rejection(
            &state,
            &stateless_policy_context("/v1/responses"),
            Some(&Bytes::copy_from_slice(
                br#"{"previous_response_id":"resp_123","store":false}"#
            )),
        )
        .is_none());
    }

    #[tokio::test]
    async fn stateless_policy_rejects_store_true() {
        let message = stateless_policy_error_message(r#"{"store":true}"#).await;
        assert_eq!(message, "store=true is not supported; use store=false");
    }

    #[tokio::test]
    async fn stateless_policy_rejects_background_true() {
        let message = stateless_policy_error_message(r#"{"background":true}"#).await;
        assert_eq!(message, "background=true is not supported");
    }

    #[tokio::test]
    async fn stateless_policy_rejects_conversation() {
        let message = stateless_policy_error_message(r#"{"conversation":"conv_1"}"#).await;
        assert_eq!(message, "conversation is not supported");
    }

    #[test]
    fn stateless_policy_applies_to_all_stateful_routes() {
        let state = AppState::new().expect("state should build");
        for path in [
            "/v1/responses",
            "/v1/responses/compact",
            "/v1/chat/completions",
            "/v1/alpha/search",
        ] {
            let context = stateless_policy_context(path);
            assert!(
                maybe_build_stateless_policy_rejection(
                    &state,
                    &context,
                    Some(&Bytes::from_static(br#"{"store":true}"#)),
                )
                .is_some(),
                "path should reject store=true: {path}"
            );
        }
    }

    #[test]
    fn stateless_policy_allows_store_false_and_absent() {
        let context = stateless_policy_context("/v1/responses");
        let state = AppState::new().expect("state should build");
        for body in [r#"{"store":false}"#, r#"{"model":"gpt-5"}"#] {
            assert!(
                maybe_build_stateless_policy_rejection(
                    &state,
                    &context,
                    Some(&Bytes::copy_from_slice(body.as_bytes())),
                )
                .is_none(),
                "body should pass: {body}"
            );
        }
    }
}
