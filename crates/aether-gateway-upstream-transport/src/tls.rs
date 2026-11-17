//! Process-global rustls crypto provider setup for the direct transport.
//!
//! The installer is `aether_http::ensure_rustls_crypto_provider` (`crates/aether-http/src/tls.rs`)
//! and it is the only one the library crates carry: the notification layer's SMTP path calls the
//! same function, and it installs the aws-lc-rs provider at most once per process. Building a
//! `rustls::ClientConfig` here therefore never depends on which component reached it first —
//! they all reach the same function.

/// Installs the aws-lc-rs rustls crypto provider once per process.
///
/// Re-exported so `crate::tls::ensure_rustls_crypto_provider` keeps meaning "the transport's
/// entry point" without carrying a second `Once`.
pub use aether_http::ensure_rustls_crypto_provider;
