//! App-side shim for OAuth proxy resolution.
//!
//! The decision logic now lives in `aether-oauth`'s `gateway::proxy` module and
//! takes the `OAuthProxyResolver` port. The gateway implements that port for
//! `AppState` (identity flows, system proxy only) and for `AdminAppState<'_>`
//! (admin provider operations, which also accept a temporary node id and a
//! per-operation configured proxy) in [`super::gateway_ports`].
//!
//! This file only keeps the historical `crate::oauth::*` paths working.

pub(crate) use aether_oauth::gateway::proxy::*;
