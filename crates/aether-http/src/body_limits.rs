//! Operator-facing body-size ceilings.
//!
//! Three limits share one parser and one finite safety ceiling: `max_request_body_bytes` (after
//! `Content-Encoding` decoding, and for uncompressed bodies as-is),
//! `max_redacted_sync_response_body_bytes` (the sync-response copy that may be retained for
//! diagnostics), and `max_internal_buffered_body_bytes` (internal aggregation and direct
//! execution-runtime paths, which buffer whole bodies without holding a frontdoor body-budget
//! permit).
//!
//! A configured value of `0` means "as large as the operator asked", but a finite ceiling still
//! applies, so a hostile or mistyped setting cannot turn into an unbounded allocation. Each limit
//! is read once on first use and reused afterwards, so an operator cannot change it under a
//! running process. Splitting the parser across callers is how the three limits drift apart.

use std::sync::LazyLock;

const MAX_REQUEST_BODY_MB_ENV: &str = "AETHER_MAX_REQUEST_BODY_MB";
const MAX_REDACTED_SYNC_RESPONSE_BODY_MB_ENV: &str = "AETHER_MAX_REDACTED_SYNC_RESPONSE_BODY_MB";
const MAX_INTERNAL_BUFFERED_BODY_MB_ENV: &str = "AETHER_MAX_INTERNAL_BUFFERED_BODY_MB";

const DEFAULT_MAX_REQUEST_BODY_BYTES: u64 = 256 * 1024 * 1024;
const DEFAULT_MAX_REDACTED_SYNC_RESPONSE_BODY_BYTES: u64 = 64 * 1024 * 1024;
const DEFAULT_MAX_INTERNAL_BUFFERED_BODY_BYTES: u64 = 64 * 1024 * 1024;

/// A finite ceiling remains in force even when an operator uses the historical
/// `0`/oversized value to request an effectively unlimited body.  This protects
/// direct execution-runtime and internal aggregation paths that do not hold a
/// frontdoor body-budget permit.  It does not apply to streaming bodies.
pub const MAX_CONFIGURED_BUFFERED_BODY_BYTES: u64 = 256 * 1024 * 1024;

static MAX_REQUEST_BODY_BYTES: LazyLock<u64> = LazyLock::new(|| {
    body_limit_bytes_from_env(MAX_REQUEST_BODY_MB_ENV, DEFAULT_MAX_REQUEST_BODY_BYTES)
});

static MAX_REDACTED_SYNC_RESPONSE_BODY_BYTES: LazyLock<u64> = LazyLock::new(|| {
    body_limit_bytes_from_env(
        MAX_REDACTED_SYNC_RESPONSE_BODY_MB_ENV,
        DEFAULT_MAX_REDACTED_SYNC_RESPONSE_BODY_BYTES,
    )
});

static MAX_INTERNAL_BUFFERED_BODY_BYTES: LazyLock<u64> = LazyLock::new(|| {
    body_limit_bytes_from_env(
        MAX_INTERNAL_BUFFERED_BODY_MB_ENV,
        DEFAULT_MAX_INTERNAL_BUFFERED_BODY_BYTES,
    )
});

fn body_limit_bytes_from_env(name: &str, default_bytes: u64) -> u64 {
    let value = std::env::var(name).ok();
    body_limit_bytes(value.as_deref(), default_bytes)
}

/// Parses one `<N>` MiB setting.
///
/// A configured zero disables the optional lower cap, while the finite safety
/// ceiling still prevents an unbounded allocation. Malformed values fall back to
/// `default_bytes`.
fn body_limit_bytes(value: Option<&str>, default_bytes: u64) -> u64 {
    let configured = match value.map(str::trim).filter(|value| !value.is_empty()) {
        Some("0") => MAX_CONFIGURED_BUFFERED_BODY_BYTES,
        Some(value) => match value.parse::<u64>() {
            Ok(value) if value > 0 => value
                .checked_mul(1024 * 1024)
                .unwrap_or(MAX_CONFIGURED_BUFFERED_BODY_BYTES),
            _ => default_bytes,
        },
        None => default_bytes,
    };
    configured.min(MAX_CONFIGURED_BUFFERED_BODY_BYTES)
}

/// Operator cap applied to a request body after `Content-Encoding` decoding.
pub fn max_request_body_bytes() -> u64 {
    *MAX_REQUEST_BODY_BYTES
}

/// Operator cap on the sync response body a diagnostics path may retain.
pub fn max_redacted_sync_response_body_bytes() -> u64 {
    *MAX_REDACTED_SYNC_RESPONSE_BODY_BYTES
}

/// Ceiling, in bytes, for a body an internal path is allowed to buffer whole.
pub fn max_internal_buffered_body_bytes() -> usize {
    usize::try_from(*MAX_INTERNAL_BUFFERED_BODY_BYTES)
        .unwrap_or(usize::MAX)
        .min(usize::try_from(MAX_CONFIGURED_BUFFERED_BODY_BYTES).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use super::MAX_CONFIGURED_BUFFERED_BODY_BYTES;

    // These two cases are the hot-path guarantees: an absent or malformed
    // setting falls back to the default, and `0` or an oversized value resolves
    // to the finite ceiling rather than to an unbounded allocation.
    #[test]
    fn body_limits_use_safe_default_and_finite_unlimited_override() {
        let default = 64 * 1024 * 1024;
        assert_eq!(super::body_limit_bytes(None, default), default);
        assert_eq!(super::body_limit_bytes(Some("invalid"), default), default);
        assert_eq!(
            super::body_limit_bytes(Some("0"), default),
            MAX_CONFIGURED_BUFFERED_BODY_BYTES
        );
        assert_eq!(
            super::body_limit_bytes(Some("999999999999"), default),
            MAX_CONFIGURED_BUFFERED_BODY_BYTES
        );
    }

    #[test]
    fn positive_body_limit_is_converted_from_mibibytes() {
        assert_eq!(
            super::body_limit_bytes(Some(" 8 "), 64 * 1024 * 1024),
            8 * 1024 * 1024
        );
    }

    #[test]
    fn every_limit_clamps_to_the_same_ceiling() {
        assert_eq!(
            super::body_limit_bytes(Some("0"), 1),
            MAX_CONFIGURED_BUFFERED_BODY_BYTES
        );
        assert_eq!(
            super::body_limit_bytes(Some("4096"), 1),
            MAX_CONFIGURED_BUFFERED_BODY_BYTES
        );
    }
}
