//! Direct upstream transport for the Aether gateway.
//!
//! This crate owns exactly one thing: driving a single upstream HTTP call and
//! decoding what comes back.  It is the code that used to live in
//! `apps/aether-gateway/src/execution_runtime/{transport,kiro_cache,response_header_rules,stream_read_timeout,admission}.rs`
//! and it is deliberately `AppState`-free:
//!
//! * [`transport`] — request building, the `reqwest`/browser-`wreq` send paths,
//!   the sharded direct client cache, redirect/proxy/TLS policy, and response
//!   body decompression + base64/JSON decoding.
//! * [`stream_read_timeout`] — idle-read and empty-chunk helpers shared by every
//!   upstream body stream.
//! * [`kiro_cache`] — Kiro prompt-cache simulation and accounting.
//! * [`response_header_rules`] — pure endpoint-response-header rule plumbing.
//! * [`admission`] — the `UpstreamExecutionGateProvider` port (the gateway app
//!   implements it for its own state).
//! * [`hooks`] — the only two facts the gateway app injects at runtime: its
//!   upstream-target admission budget and its frontdoor self-loop detector.
//!
//! Everything that needs the gateway's state — the sync execution entry points,
//! manual-proxy traffic accounting, the `AppState` side of the execution gate,
//! and `GatewayError` mapping — stayed in the app under
//! `execution_runtime::direct_sync_glue`, `execution_runtime::upstream_execution_gate`,
//! and `execution_runtime::transport` (a forwarding module).

pub mod admission;
pub mod hooks;
pub mod kiro_cache;
pub mod response_header_rules;
pub mod stream_pump;
pub mod stream_read_timeout;
pub mod target_admission;
pub mod transport;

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
