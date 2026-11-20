//! Key resolution for retired Python-Fernet ciphertext.
//!
//! Production no longer decrypts Python-Fernet values; callers reject the shape
//! directly. The `testkit` feature keeps the old codec available for fixture
//! round-trips only.

use std::borrow::Cow;

#[cfg(any(test, feature = "testkit"))]
use aether_crypto::encrypt_python_fernet_plaintext;

/// The key the gateway's own test suite configures on its fixture states.
///
/// Test builds — of this crate and of any dependent crate that enables
/// [`testkit`](crate) — fall back to it when a host has no key configured, which
/// is what the app did while this code lived in the binary.
#[cfg(any(test, feature = "testkit"))]
pub const DEV_FERNET_KEY: &str = "qGVbbzTSey8Hi1DRtS6wkb2jL33pRBHXTQW-GO6qne0=";

/// Resolves the key the retired format probe would have used.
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

/// Seals `plaintext` with the retired codec, for tests that need to plant a
/// pre-migration row. Never compiled into production.
#[cfg(any(test, feature = "testkit"))]
pub fn encrypt_catalog_secret_with_configured_key_fallbacks(
    encryption_key: Option<&str>,
    plaintext: &str,
) -> Option<String> {
    let encryption_key = effective_catalog_encryption_key_from_config(encryption_key)?;
    encrypt_python_fernet_plaintext(encryption_key.as_ref(), plaintext).ok()
}
