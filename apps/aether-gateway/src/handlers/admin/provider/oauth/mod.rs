//! The provider OAuth surface: a shim over `aether-domain-provider`'s two OAuth halves.
//!
//! `oauth/{dispatch,duplicates,errors,state}` lives in [`aether_domain_provider::oauth`]
//! and `oauth/{quota,provisioning,runtime}` in [`aether_domain_provider::oauth_quota`].
//! They stay two halves because they call each other: provisioning writes the keys the
//! dispatch routes authorize, and the dispatch routes report what the quota probe found.
//!
//! What is left here is what has to know about *this* process: `runtime`, which keeps
//! `spawn_provider_oauth_account_state_refresh_after_update` because its future owns an
//! `AppState`; `quota`, which holds the in-app state-machine tests; and the four
//! re-exports below, which keep the `provider::oauth::{dispatch,duplicates,errors,state}::…`
//! spelling. They are `use` rather than `pub use`, since every caller is `pub(crate)`.

pub(crate) mod quota;
pub(crate) mod runtime;

#[cfg(test)]
pub(crate) use aether_domain_provider::oauth::dispatch;
