//! Shim onto `aether-public-support`'s `monitoring` module, plus the crate's host impl.
//!
//! This module keeps the `support_monitoring::maybe_build_local_user_monitoring_response`
//! path `support.rs` already spells, and re-exports the crate's dispatcher. [`host`] is
//! `impl SupportHost for AppState`, one host for all three blocks
//! `aether-public-support` moved (announcements, this family and the connection probe),
//! which is why it sits here rather than in three files.
//!
//! The family test needs an `AppState` for the unhandled-monitoring-route 501: no
//! crate-side host could reproduce what this process answers without reimplementing
//! `AppState::new()`.

#[path = "monitoring/host.rs"]
mod host;

pub(super) use aether_public_support::monitoring::maybe_build_local_user_monitoring_response;

#[cfg(test)]
mod tests {
    use super::maybe_build_local_user_monitoring_response;
    use crate::control::{GatewayControlDecision, GatewayPublicRequestContext};
    use crate::AppState;
    use axum::body::to_bytes;
    use axum::http::{HeaderMap, Method, StatusCode, Uri};

    fn request_context(method: Method, uri: &str, route_kind: &str) -> GatewayPublicRequestContext {
        GatewayPublicRequestContext::from_request_parts(
            "trace-monitoring-unhandled",
            &method,
            &uri.parse::<Uri>().expect("uri should parse"),
            &HeaderMap::new(),
            Some(GatewayControlDecision::synthetic(
                uri,
                Some("public_support".to_string()),
                Some("monitoring_user".to_string()),
                Some(route_kind.to_string()),
                Some("user:monitoring".to_string()),
            )),
        )
    }

    #[tokio::test]
    async fn monitoring_unhandled_route_returns_local_not_implemented_response() {
        let state = AppState::new().expect("gateway should build");
        let request_context = request_context(
            Method::GET,
            "/api/monitoring/my-audit-logs/history",
            "audit_logs",
        );
        let response =
            maybe_build_local_user_monitoring_response(&state, &request_context, &HeaderMap::new())
                .await
                .expect("monitoring handler should return response");

        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body should read");
        let payload: serde_json::Value =
            serde_json::from_slice(&body).expect("json body should parse");
        assert_eq!(
            payload["detail"],
            "public support route not implemented in rust frontdoor"
        );
        // Unauthenticated requests must not learn the internal route taxonomy.
        assert!(payload.get("route_family").is_none());
        assert!(payload.get("route_kind").is_none());
        assert_eq!(
            payload["request_path"],
            "/api/monitoring/my-audit-logs/history"
        );
    }
}
