//! Direct upstream transport for the Aether gateway.
//!
//! This crate owns one thing: driving a single upstream HTTP call and decoding
//! what comes back. It is `AppState`-free. [`transport`] builds requests, sends
//! them through `reqwest` over rustls, caches sharded direct clients and owns
//! redirect, proxy, TLS and decompression policy; [`websocket_transport`]
//! establishes upstream WebSockets over `tokio-tungstenite` with the same
//! execution-safe DNS, proxy and rustls policy. The other modules add
//! [`stream_read_timeout`], [`kiro_cache`], [`response_header_rules`], the
//! [`admission`] port and the two runtime [`hooks`].
//!
//! Everything that needs the gateway's state stayed in the app, under
//! `execution_runtime::direct_sync_glue` and `upstream_execution_gate`.

pub mod admission;
pub mod hooks;
pub mod kiro_cache;
pub mod kiro_web_search;
pub mod response_header_rules;
pub mod stream_pump;
pub mod stream_read_timeout;
pub mod target_admission;
pub mod transport;
pub mod websocket_transport;

#[cfg(test)]
mod test_support;

/// Process-global rustls provider setup used while building upstream TLS
/// configs. Only `ensure_rustls_crypto_provider` is public.
mod tls;

pub use admission::{UpstreamExecutionGateProvider, UPSTREAM_EXECUTION_GATE_NAME};
pub use hooks::{
    install_frontdoor_self_loop_detector, install_upstream_target_gate_limit_source,
    DEFAULT_UPSTREAM_TARGET_GATE_LIMIT,
};
pub use kiro_cache::*;
pub use response_header_rules::*;
pub use stream_read_timeout::*;
pub use tls::ensure_rustls_crypto_provider;
pub use transport::*;
