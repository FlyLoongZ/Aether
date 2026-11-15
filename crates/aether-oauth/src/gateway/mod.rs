//! Gateway-side OAuth code that used to reach straight into `AppState`.
//!
//! Two concerns live here:
//!
//! * [`state_store`] — the single-use nonce records carried between the
//!   authorize redirect and the provider callback;
//! * [`proxy`] — the proxy snapshot an OAuth network context must use.
//!
//! Both need facts only the gateway owns (runtime KV, the runtime secret
//! envelope, the proxy node table). Those are declared as the narrow ports in
//! [`ports`]; the gateway implements them for `AppState` / `AdminAppState`, and
//! the logic in this module stays testable with a stub host.
//!
//! The HTTP execution side is *not* here on purpose: `OAuthHttpExecutor` still
//! needs the gateway execution runtime, so its implementation lives in the app.

pub mod identity_ports;
pub mod identity_repo;
pub mod ports;
pub mod proxy;
pub mod state_store;

pub use identity_ports::{
    IdentityOAuthHost, IdentityOAuthProviderSource, IdentityOAuthUserRepository,
    IdentityOAuthWalletProvisioner, SystemConfigJsonSource,
};
pub use identity_repo::{
    bind_identity_oauth_to_user, get_enabled_identity_oauth_provider_config,
    list_bindable_identity_oauth_providers, list_enabled_identity_oauth_providers,
    list_identity_oauth_links, lock_identity_oauth_mutation, resolve_identity_oauth_login_user,
    unbind_identity_oauth, IdentityOAuthAccountError, IdentityOAuthLinkSummary,
    IdentityOAuthProviderSummary,
};
pub use ports::{OAuthProxyResolver, OAuthStateKv, OAuthStateSecretSealer};
pub use proxy::{
    resolve_identity_oauth_network_context, resolve_provider_oauth_operation_proxy_snapshot,
    unavailable_proxy_snapshot,
};
pub use state_store::{
    consume_identity_oauth_state, decode_identity_oauth_state, identity_oauth_state_secret_purpose,
    identity_oauth_state_storage_key, is_generated_oauth_nonce, is_lower_hex_sha256,
    load_identity_oauth_state, save_identity_oauth_state, validate_identity_oauth_state,
    IdentityOAuthStateMode, StoredIdentityOAuthState, IDENTITY_OAUTH_STATE_SECRET_PURPOSE,
};
