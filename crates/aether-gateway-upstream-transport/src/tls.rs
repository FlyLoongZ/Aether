//! Process-global rustls crypto provider setup for the direct transport.
//!
//! The gateway app installs the same provider in `tls::ensure_rustls_crypto_provider`.
//! `aws_lc_rs::default_provider().install_default()` is process-global and
//! idempotent, so this crate keeps its own copy instead of reaching back into
//! the app: building a `rustls::ClientConfig` here must never depend on whether
//! the app happened to call its installer first.

use std::sync::Once;

/// Installs the aws-lc-rs rustls crypto provider once per process.
///
/// The provider is process-global; repeated calls are intentionally ignored.
pub fn ensure_rustls_crypto_provider() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}
