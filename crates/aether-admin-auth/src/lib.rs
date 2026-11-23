//! The admin auth handler family, below the gateway binary.
//!
//! Four route groups answer "who may talk to this gateway": the IP blacklist and
//! whitelist (`/api/admin/security/ip/…`), the standalone API keys that own a
//! wallet (`/api/admin/api-keys`), the LDAP module config and probe
//! (`/api/admin/ldap/…`), and the identity-OAuth provider registry
//! (`/api/admin/oauth/providers/…`). Per-user keys are `aether-domain-users`'.
//!
//! Every entry point takes `&AdminAppState<'_, H>` with `H: AuthHost + ?Sized`, and the
//! handle derefs to `H`. The impl stays in the app, where `GatewayError::into_contract_error`
//! keeps a `Client { status }` from becoming a 500.

#![recursion_limit = "256"]

pub mod host;
pub mod security;

mod api_keys;
mod ldap;
mod oauth_config;
mod oauth_routes;
mod routes;

pub use self::host::AuthHost;
pub use self::oauth_routes::maybe_build_local_admin_oauth_response;
pub use self::routes::maybe_build_local_admin_auth_response;

/// Roll back the rows a standalone-API-key request created when its wallet could not be
/// provisioned. Exported for the two tests that pin its rule, "remove an untouched wallet,
/// keep a funded one"; they seed the app's in-memory stores and so cannot live here.
pub use self::api_keys::compensate_standalone_api_key_creation;

/// The message the LDAP connection probe answers with when the dial or the bind fails.
///
/// Exported because [`AuthHost::mock_ldap_connection_test`] must answer the same text from
/// the app side; a second literal would let the two disagree.
pub use self::ldap::ADMIN_LDAP_TEST_FAILURE_MESSAGE;
