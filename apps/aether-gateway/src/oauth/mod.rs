//! The app side of `aether-oauth`'s gateway ports.
//!
//! * [`gateway_ports`]: `AppState` as `OAuthStateKv`, `OAuthStateSecretSealer`,
//!   `OAuthProxyResolver` and the four identity-account capabilities.
//! * [`http_executor`]: `AppState` as `ExecutionRuntimeHost`, plus the `AdminAppState`-taking
//!   constructor of the executor wrapper.
//! * [`state_store`] / [`proxy`]: one-line re-export shims for the `crate::oauth::*` paths.
//!   `state_store` is `cfg(test)` because a `pub(crate) use` nobody names is an
//!   `unused_imports` error under `-D warnings`.
//!
//! The port impls, the mutation lock and the proxy snapshot resolver stay because the admin
//! provider flows still call them.

mod gateway_ports;
mod http_executor;
mod proxy;
// Test-only, see the module doc: nothing outside `#[cfg(test)]` names a state
// store item any more, and a `pub(crate) use` nobody names fails `-D warnings`.
#[cfg(test)]
mod state_store;

pub(crate) use http_executor::GatewayOAuthHttpExecutor;
// The mutation lock is a pure crate-side item: no host state is involved, so it
// is re-exported rather than wrapped.
pub(crate) use aether_oauth::gateway::lock_identity_oauth_mutation;
pub(crate) use proxy::resolve_provider_oauth_operation_proxy_snapshot;
#[cfg(test)]
pub(crate) use state_store::identity_oauth_state_storage_key;
#[cfg(test)]
pub(crate) use state_store::{
    load_identity_oauth_state, save_identity_oauth_state, IdentityOAuthStateMode,
    StoredIdentityOAuthState,
};
