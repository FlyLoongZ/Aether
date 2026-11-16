//! The bundle an admin route dispatcher hands a family entry point.

use std::net::SocketAddr;

use axum::body::Bytes;
use axum::http::HeaderMap;

use crate::{AdminAppState, AdminHostCore, AdminRequestContext, GatewayPublicRequestContext};

/// Everything an admin route decision needs, in one `Copy` value.
///
/// `Copy`/`Clone` are manual for the same reason as [`AdminAppState`]'s: a
/// derived impl would demand `H: Copy` and the real host is not `Copy`.
pub struct AdminRouteRequest<'a, H: AdminHostCore + ?Sized> {
    state: AdminAppState<'a, H>,
    request_context: AdminRequestContext<'a>,
    remote_addr: &'a SocketAddr,
    request_headers: &'a HeaderMap,
    request_body: Option<&'a Bytes>,
}

impl<'a, H: AdminHostCore + ?Sized> Clone for AdminRouteRequest<'a, H> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<'a, H: AdminHostCore + ?Sized> Copy for AdminRouteRequest<'a, H> {}

impl<'a, H: AdminHostCore + ?Sized> AdminRouteRequest<'a, H> {
    pub fn new(
        state: &'a H,
        request_context: &'a GatewayPublicRequestContext,
        remote_addr: &'a SocketAddr,
        request_headers: &'a HeaderMap,
        request_body: Option<&'a Bytes>,
    ) -> Self {
        Self {
            state: AdminAppState::new(state),
            request_context: AdminRequestContext::new(request_context),
            remote_addr,
            request_headers,
            request_body,
        }
    }

    pub fn state(self) -> AdminAppState<'a, H> {
        self.state
    }

    pub fn request_context(self) -> AdminRequestContext<'a> {
        self.request_context
    }

    pub fn remote_addr(self) -> &'a SocketAddr {
        self.remote_addr
    }

    pub fn request_headers(self) -> &'a HeaderMap {
        self.request_headers
    }

    pub fn request_body(self) -> Option<&'a Bytes> {
        self.request_body
    }
}
