//! Upstream WebSocket handshake and frame conversion — the implementation lives
//! in `aether_gateway_upstream_transport::websocket_transport`.
//!
//! The re-export keeps the `crate::handlers::proxy::websocket::transport::…`
//! paths its callers use.

pub(crate) use aether_gateway_upstream_transport::websocket_transport::*;
