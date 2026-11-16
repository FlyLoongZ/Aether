//! The legacy Python-Fernet readers every envelope format falls back to.
//!
//! Deployments that predate `aether-secret:v1` wrote ciphertext with the Python
//! gateway's Fernet key. Those rows still have to open, and every `open_*`
//! function in this crate therefore ends in the same two steps: resolve the key
//! the host configured (or the environment's `ENCRYPTION_KEY`), then try the
//! Fernet reader. Keeping the resolution in one place is what makes "no key
//! configured" mean the same thing for every format.

use std::borrow::Cow;

use aether_crypto::decrypt_python_fernet_ciphertext;
#[cfg(any(test, feature = "testkit"))]
use aether_crypto::encrypt_python_fernet_plaintext;

/// The key the gateway's own test suite configures on its fixture states.
///
/// Test builds — of this crate and of any dependent crate that enables
/// [`testkit`](crate) — fall back to it when a host has no key configured, which
/// is what the app did while this code lived in the binary.
#[cfg(any(test, feature = "testkit"))]
pub const DEV_FERNET_KEY: &str = "qGVbbzTSey8Hi1DRtS6wkb2jL33pRBHXTQW-GO6qne0=";

/// Opens a legacy Python-Fernet ciphertext with the host's key.
pub fn decrypt_catalog_secret_with_fallbacks(
    encryption_key: Option<&str>,
    ciphertext: &str,
) -> Option<String> {
    let encryption_key = effective_catalog_encryption_key_from_config(encryption_key)?;
    decrypt_python_fernet_ciphertext(encryption_key.as_ref(), ciphertext).ok()
}

/// Resolves the key the legacy formats use.
///
/// The host's configured key wins; an unset key falls back to the environment's
/// `ENCRYPTION_KEY`, and only in test builds to [`DEV_FERNET_KEY`]. `None` means
/// "this deployment has no key at all", which every caller treats as "cannot
/// open" instead of guessing.
pub fn effective_catalog_encryption_key_from_config(
    encryption_key: Option<&str>,
) -> Option<Cow<'_, str>> {
    let encryption_key = encryption_key.map(str::trim).unwrap_or("");
    if !encryption_key.is_empty() {
        return Some(Cow::Borrowed(encryption_key));
    }
    if let Ok(candidate) = std::env::var("ENCRYPTION_KEY") {
        let trimmed = candidate.trim();
        if !trimmed.is_empty() {
            return Some(Cow::Owned(trimmed.to_string()));
        }
    }
    #[cfg(any(test, feature = "testkit"))]
    const FALLBACK_ENCRYPTION_KEY: Option<&str> = Some(DEV_FERNET_KEY);
    #[cfg(not(any(test, feature = "testkit")))]
    const FALLBACK_ENCRYPTION_KEY: Option<&str> = None;

    FALLBACK_ENCRYPTION_KEY.map(Cow::Borrowed)
}

/// Seals `plaintext` the way the legacy readers expect, for tests that need to
/// plant a pre-migration row.
#[cfg(any(test, feature = "testkit"))]
pub fn encrypt_catalog_secret_with_configured_key_fallbacks(
    encryption_key: Option<&str>,
    plaintext: &str,
) -> Option<String> {
    let encryption_key = effective_catalog_encryption_key_from_config(encryption_key)?;
    encrypt_python_fernet_plaintext(encryption_key.as_ref(), plaintext).ok()
}
