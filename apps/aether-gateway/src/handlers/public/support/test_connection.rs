//! Shim onto `aether-public-support`'s `test_connection` module.
//!
//! The block moved out of `handlers/public/support/` whole; this module keeps the
//! `support_test_connection::maybe_build_local_test_connection_response` path
//! `support.rs` already spells, so nothing outside it had to change.
//!
//! The only name that crosses this boundary is the dispatcher. The capability the
//! probe needs from the process — the OAuth resolve, the envelope-opening
//! catalogue reads and the limiter — is `impl SupportHost for AppState`, in
//! `support/monitoring/host.rs`, because one host serves all three blocks this
//! crate moved.

pub(super) use aether_public_support::test_connection::maybe_build_local_test_connection_response;
