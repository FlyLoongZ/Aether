//! App-side shim for the identity OAuth state store.
//!
//! The implementation now lives in `aether-oauth`'s `gateway::state_store`
//! module. It used to take `&AppState`; the ports it needs (`OAuthStateKv` for
//! the runtime KV, `OAuthStateSecretSealer` for the runtime secret envelope) are
//! implemented for `AppState` in [`super::gateway_ports`].
//!
//! This file only keeps the historical `crate::oauth::*` paths working. A glob
//! rather than an item list because `identity_oauth_state_storage_key` is used
//! by tests only — listing it here would warn as unused in non-test builds.

pub(crate) use aether_oauth::gateway::state_store::*;
