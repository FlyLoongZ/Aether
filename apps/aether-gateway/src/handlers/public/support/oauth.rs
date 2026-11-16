//! App-side shim for the `oauth` route family.
//!
//! The family lives in `aether-public-auth`'s `oauth` module. It cannot name
//! `AppState`, so every fact it needs from this process is the
//! [`aether_public_auth::PublicOAuthHost`] composition, which `AppState` already
//! satisfies through the `aether_oauth::gateway` port impls in [`crate::oauth`],
//! the `PublicAuthHost` impl in `handlers/public/support/auth/host.rs` and
//! `Clone`.
//!
//! This file only keeps the `support.rs` call site working: one forward, no
//! `impl`.

use crate::control::GatewayPublicRequestContext;
use crate::AppState;
use axum::body::{Body, Bytes};
use axum::http::{self, Response};

pub(super) async fn maybe_build_local_oauth_response(
    state: &AppState,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    client_ip: std::net::IpAddr,
    request_body: Option<&Bytes>,
) -> Option<Response<Body>> {
    aether_public_auth::maybe_build_local_oauth_response(
        state,
        request_context,
        headers,
        client_ip,
        request_body,
    )
    .await
}
