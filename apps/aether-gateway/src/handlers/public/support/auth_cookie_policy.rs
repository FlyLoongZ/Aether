//! Shim onto `aether-public-auth`'s cookie policy.
//!
//! `support.rs` runs every public support response through the refresh-cookie
//! rewrite on the way out, whichever family built it, so the file keeps its
//! `support_auth_cookie_policy::finalize_refresh_cookie` path. The rules
//! themselves — Origin, trusted `X-Forwarded-Proto`, the configured public base
//! URL, and the same-site downgrade — moved with the family.

pub(super) use aether_public_auth::auth_cookie_policy::finalize_refresh_cookie;
