//! The auth family: a thin shim over `aether_admin_auth`.
//!
//! The three re-exports keep the `crate::handlers::admin::auth::…` call sites:
//! `handlers/admin/routes.rs` dispatches through
//! `maybe_build_local_admin_auth_response`, `system::routes` interleaves
//! `maybe_build_local_admin_oauth_response`, and the control security tests drive
//! `auth::security`. They are plain `use`, not wrappers: the crate returns
//! `aether_contracts::ContractError` and `GatewayError: From<ContractError>` already
//! converts it.
//!
//! `host` is `impl AuthHost for AppState`. `tests` holds the standalone-API-key
//! compensation cases, which seed the app's in-memory wallet store and API-key repository.

pub(super) use aether_admin_auth::maybe_build_local_admin_auth_response;
pub(super) use aether_admin_auth::maybe_build_local_admin_oauth_response;
#[cfg(test)]
pub(crate) use aether_admin_auth::security;

mod host;

#[cfg(test)]
mod tests;
