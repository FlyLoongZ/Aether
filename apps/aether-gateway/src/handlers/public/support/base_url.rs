//! Shim onto `aether-public-auth`'s public base-URL derivation.
//!
//! The profile page builds the verification link it puts in an email on this, so
//! the rule — explicit env var, else trusted-proxy headers, else `Host` — moved
//! with the auth family it serves. The path is unchanged for that caller.
