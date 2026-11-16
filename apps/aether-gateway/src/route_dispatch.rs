//! Route dispatchers for the admin and public fallbacks inside the proxy pipeline.
//!
//! Calling those tables directly from the proxy path pulls their state into the proxy
//! surface, and `ProxyState` would have to mirror most of `AppState`. These traits invert
//! that: the proxy names a dispatcher, and the composition root decides who implements it.
//! The impls live next to the tables they call (`handlers::admin`,
//! `handlers::public::support`), so the dependency arrow points into those tables instead of
//! out of the proxy tree.
//!
//! The traits cannot move into `aether-gateway-control`: their signatures return
//! `GatewayError`, which that crate cannot name. The module sits at the crate root because
//! the impls below reach into `handlers::admin` and `handlers::public`; keeping them in
//! `control` would make `handlers -> control` a two-way edge, and `router` holds the
//! `AppState` that carries these slots.

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

use async_trait::async_trait;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Response};

use crate::control::GatewayPublicRequestContext;
use crate::state::AppState;
use crate::GatewayError;

/// Hands the request to the admin route table.
#[async_trait]
pub(crate) trait AdminRouteDispatcher: Send + Sync {
    async fn dispatch(
        &self,
        request_context: &GatewayPublicRequestContext,
        remote_addr: &SocketAddr,
        request_headers: &HeaderMap,
        request_body: Option<&Bytes>,
    ) -> Result<Option<Response<Body>>, GatewayError>;
}

/// Hands the request to the public-support route table.
#[async_trait]
pub(crate) trait PublicSupportRouteDispatcher: Send + Sync {
    async fn dispatch(
        &self,
        request_context: &GatewayPublicRequestContext,
        headers: &HeaderMap,
        remote_addr: &SocketAddr,
        client_ip: std::net::IpAddr,
        request_body: Option<&Bytes>,
    ) -> Option<Response<Body>>;
}

/// Hands the request to the AI-public route table.
#[async_trait]
pub(crate) trait AiPublicRouteDispatcher: Send + Sync {
    async fn dispatch(
        &self,
        request_context: &GatewayPublicRequestContext,
        request_body: Option<&Bytes>,
    ) -> Option<Response<Body>>;
}

/// Default implementations, wired by `build_router_with_state`.
///
/// Each holds the state it needs so the trait signatures stay free of
/// `AppState`; that is what lets the traits move down later unchanged.
pub(crate) struct GatewayAdminRoutes {
    pub(crate) app: Arc<AppState>,
}

#[async_trait]
impl AdminRouteDispatcher for GatewayAdminRoutes {
    async fn dispatch(
        &self,
        request_context: &GatewayPublicRequestContext,
        remote_addr: &SocketAddr,
        request_headers: &HeaderMap,
        request_body: Option<&Bytes>,
    ) -> Result<Option<Response<Body>>, GatewayError> {
        crate::handlers::admin::maybe_build_local_admin_response(
            crate::admin_api::AdminRouteRequest::new(
                self.app.as_ref(),
                request_context,
                remote_addr,
                request_headers,
                request_body,
            ),
        )
        .await
    }
}

pub(crate) struct GatewayPublicSupportRoutes {
    pub(crate) app: Arc<AppState>,
}

#[async_trait]
impl PublicSupportRouteDispatcher for GatewayPublicSupportRoutes {
    async fn dispatch(
        &self,
        request_context: &GatewayPublicRequestContext,
        headers: &HeaderMap,
        remote_addr: &SocketAddr,
        client_ip: std::net::IpAddr,
        request_body: Option<&Bytes>,
    ) -> Option<Response<Body>> {
        crate::handlers::public::support::maybe_build_local_public_support_response(
            self.app.as_ref(),
            request_context,
            headers,
            remote_addr,
            client_ip,
            request_body,
        )
        .await
    }
}

pub(crate) struct GatewayAiPublicRoutes {
    pub(crate) app: Arc<AppState>,
}

#[async_trait]
impl AiPublicRouteDispatcher for GatewayAiPublicRoutes {
    async fn dispatch(
        &self,
        request_context: &GatewayPublicRequestContext,
        request_body: Option<&Bytes>,
    ) -> Option<Response<Body>> {
        crate::handlers::public::maybe_build_local_ai_public_response(
            self.app.as_ref(),
            request_context,
            request_body,
        )
        .await
    }
}

/// Debug-friendly holder for an optional dispatcher.
///
/// `AppState` derives `Debug`; a raw `Option<Arc<dyn Trait>>` field would force
/// the traits to be `Debug`, which would make the impls require `AppState: Debug`
/// and close a cycle. A slot prints whether a dispatcher is installed and nothing
/// else.
pub(crate) struct DispatcherSlot<T: ?Sized>(Option<Arc<T>>);

impl<T: ?Sized> DispatcherSlot<T> {
    pub(crate) fn install(&mut self, dispatcher: Arc<T>) {
        self.0 = Some(dispatcher);
    }

    pub(crate) fn get(&self) -> Option<&Arc<T>> {
        self.0.as_ref()
    }
}

impl<T: ?Sized> Default for DispatcherSlot<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: ?Sized> Clone for DispatcherSlot<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: ?Sized> fmt::Debug for DispatcherSlot<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() {
            "DispatcherSlot(installed)"
        } else {
            "DispatcherSlot(none)"
        })
    }
}
