//! Resolution of the host's configured secret-encryption key.
//!
//! The envelope stack needs one root key: the host's configured value wins and an
//! unset value falls back to the environment's `ENCRYPTION_KEY`. There is no
//! build-dependent fallback: a host with no key cannot seal or open anything, and
//! every caller treats `None` as "cannot open" instead of guessing a key.

use std::borrow::Cow;

/// Resolves the key the envelope stack would use.
///
/// The host's configured key wins; an unset key falls back to the environment's
/// `ENCRYPTION_KEY`. `None` means "this deployment has no key at all".
pub fn configured_encryption_key(encryption_key: Option<&str>) -> Option<Cow<'_, str>> {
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
    None
}
