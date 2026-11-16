//! `support_wallet::dispatch` keeps its name; the switch moved to the crate.
//!
//! `handlers/public/support.rs` calls
//! `support_wallet::dispatch::maybe_build_local_wallet_response(state, ..)`, so
//! this module has to exist as a path even though it no longer holds the
//! fourteen route-kind comparisons. Re-exporting the crate's generic function
//! means the call site infers `H = AppState` and keeps its spelling; a wrapper
//! would only forward the same five arguments.

pub(in crate::handlers::public::support) use aether_public_wallet::wallet::dispatch::maybe_build_local_wallet_response;
