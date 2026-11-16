//! The dashboard family's `AppState` test, and nothing else.
//!
//! `aether-public-catalog` owns the code (`dashboard` + `dashboard_filters`) and
//! `support.rs` imports the route switch from there. What stays is the unhandled
//! route test: it constructs an `AppState` and asserts the *not-implemented*
//! envelope, so it cannot leave the binary.

#[cfg(test)]
mod tests {
    use aether_public_catalog::dashboard::maybe_build_local_dashboard_response;

    use crate::control::{GatewayControlDecision, GatewayPublicRequestContext};
    use crate::AppState;
    use axum::body::to_bytes;
    use axum::http::{HeaderMap, Method, StatusCode, Uri};

    fn request_context(method: Method, uri: &str, route_kind: &str) -> GatewayPublicRequestContext {
        GatewayPublicRequestContext::from_request_parts(
            "trace-dashboard-unhandled",
            &method,
            &uri.parse::<Uri>().expect("uri should parse"),
            &HeaderMap::new(),
            Some(GatewayControlDecision::synthetic(
                uri,
                Some("public_support".to_string()),
                Some("dashboard".to_string()),
                Some(route_kind.to_string()),
                Some("user:dashboard".to_string()),
            )),
        )
    }

    #[tokio::test]
    async fn dashboard_unhandled_route_returns_local_not_implemented_response() {
        let state = AppState::new().expect("gateway should build");
        let request_context = request_context(Method::GET, "/api/dashboard/stats/history", "stats");
        let response =
            maybe_build_local_dashboard_response(&state, &request_context, &HeaderMap::new()).await;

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
        assert_eq!(payload["request_path"], "/api/dashboard/stats/history");
    }
}
