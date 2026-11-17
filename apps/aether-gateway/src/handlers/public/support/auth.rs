//! Shims onto `aether-public-auth`.
//!
//! This module keeps the `support_auth::…` paths its siblings already spell.
//! [`host`] is `impl PublicAuthHost for AppState`.
//!
//! `auth_session::resolve_authenticated_local_user` is the one adapter. Both sides answer
//! with the same `aether_admin_api::ApiError` — `aether_public_auth` re-exports it, and so
//! does `crate::error` — so the app's wallet helpers take the crate's answer with a plain
//! `?`. What the wrapper adds is the `support_auth::auth_session::…` path its siblings spell;
//! the `into_inner()`/`into()` round trip in its body is the identity that used to be a
//! conversion between two distinct types.
//!
//! The two tests need an `AppState`: the unhandled-auth-route 501 builds one, and
//! the concurrent email-challenge test needs its runtime-state KV backend.

#[path = "auth/host.rs"]
mod host;

pub(super) mod auth_registration {
    //! The two password-policy entry points the profile page shares.
}

pub(super) mod auth_session {
    //! The session surface, plus the one adapter the crate boundary needs.

    pub(crate) use aether_public_auth::auth_session::AuthenticatedLocalUserContext;

    use crate::control::GatewayPublicRequestContext;
    use crate::AppState;

    /// Resolve a bearer access token into its user and session.
    ///
    /// The crate and the app answer with the same `ApiError` (`aether_admin_api::ApiError`),
    /// so the response round trip below is identity; the wrapper stays so every sibling keeps
    /// spelling `support_auth::auth_session::…`.
    pub(crate) async fn resolve_authenticated_local_user(
        state: &AppState,
        request_context: &GatewayPublicRequestContext,
        headers: &axum::http::HeaderMap,
    ) -> Result<AuthenticatedLocalUserContext, crate::ApiError> {
        aether_public_auth::auth_session::resolve_authenticated_local_user(
            state,
            request_context,
            headers,
        )
        .await
        .map_err(|error| error.into_inner().into())
    }
}

pub(super) mod dispatch {
    //! The `/api/auth/**` dispatcher.
    pub(crate) use aether_public_auth::dispatch::maybe_build_local_auth_response;
}

pub(crate) use aether_public_auth::enforce_admin_auth_ip_rate_limit;

pub(super) use aether_public_auth::{
    build_auth_registration_settings_payload, build_auth_settings_payload,
};

#[cfg(test)]
mod tests {
    use super::dispatch::maybe_build_local_auth_response;
    use crate::control::{GatewayControlDecision, GatewayPublicRequestContext};
    use crate::AppState;
    use axum::body::to_bytes;
    use axum::http::{HeaderMap, Method, StatusCode, Uri};
    use std::net::{IpAddr, Ipv4Addr};

    fn request_context(method: Method, uri: &str, route_kind: &str) -> GatewayPublicRequestContext {
        GatewayPublicRequestContext::from_request_parts(
            "trace-auth-unhandled",
            &method,
            &uri.parse::<Uri>().expect("uri should parse"),
            &HeaderMap::new(),
            Some(GatewayControlDecision::synthetic(
                uri,
                Some("public_support".to_string()),
                Some("auth".to_string()),
                Some(route_kind.to_string()),
                Some("user:auth".to_string()),
            )),
        )
    }

    #[tokio::test]
    async fn auth_unhandled_route_returns_local_not_implemented_response() {
        let state = AppState::new().expect("gateway should build");
        let request_context = request_context(Method::POST, "/api/auth/login/history", "login");
        let response = maybe_build_local_auth_response(
            &state,
            &request_context,
            &HeaderMap::new(),
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            None,
        )
        .await
        .expect("auth handler should return response");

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
        assert_eq!(payload["request_path"], "/api/auth/login/history");
    }

    /// The concurrent-consumption rules for the email challenge and the
    /// registration proof, over `AppState`'s real runtime-state KV backend:
    /// "exactly one of two concurrent consumers sees the value" is a property of
    /// `kv_take`, which a crate-side host would have to reimplement.
    #[tokio::test]
    async fn auth_email_challenges_and_registration_proofs_are_consumed_once_concurrently() {
        use aether_public_auth::auth_email::{
            consume_auth_email_registration_proof, consume_auth_email_verification_code,
            mark_auth_email_verified, store_auth_email_verification_code,
        };

        let state = AppState::new().expect("app state should build");
        let email = "atomic@example.com";
        let token = "atomic-verification-token";
        store_auth_email_verification_code(&state, email, "123456", token, chrono::Utc::now(), 300)
            .await
            .expect("challenge should store");

        let (first_challenge, second_challenge) = tokio::join!(
            consume_auth_email_verification_code(&state, email),
            consume_auth_email_verification_code(&state, email)
        );
        assert_eq!(
            [first_challenge, second_challenge]
                .into_iter()
                .filter(|result| result.as_ref().is_ok_and(Option::is_some))
                .count(),
            1
        );

        mark_auth_email_verified(&state, email, token)
            .await
            .expect("proof should store");
        let (first_proof, second_proof) = tokio::join!(
            consume_auth_email_registration_proof(&state, email, token),
            consume_auth_email_registration_proof(&state, email, token)
        );
        assert_eq!(
            [first_proof, second_proof]
                .into_iter()
                .filter(|result| result.as_ref().is_ok_and(|consumed| *consumed))
                .count(),
            1
        );
    }
}
