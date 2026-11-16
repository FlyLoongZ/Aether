//! The provider OAuth surface: a shim over `aether-admin-provider`'s two OAuth
//! halves.
//!
//! Wave 4b moved `oauth/{dispatch,duplicates,errors,state}` (~12.8k lines) into
//! [`aether_admin_provider::oauth`], and its twin wave 4c moved
//! `oauth/{quota,provisioning,runtime}` into
//! [`aether_admin_provider::oauth_quota`]. Two waves, one directory, because the
//! two halves call each other: provisioning writes the keys the dispatch routes
//! authorize, and the dispatch routes report what the quota probe found.
//!
//! What is left here is what has to know about *this* process:
//!
//! * `provisioning` and `runtime` — thin shims. `provisioning` is a glob
//!   re-export; `runtime` keeps `spawn_provider_oauth_account_state_refresh_after_update`
//!   because its future owns an `AppState` and has to outlive the request that
//!   started it. The crate reaches it through
//!   `ProviderHost::spawn_provider_oauth_account_state_refresh_after_update`.
//! * `quota` — `oauth/quota/shared_tests.rs`, the 1,571-line in-app state-machine
//!   test file, plus whatever the quota shim still needs.
//! * the four re-exports below, so the ~70 import sites that spelled
//!   `provider::oauth::{dispatch,duplicates,errors,state}::…` kept their spelling.
//!   They are `use` rather than `pub use` because every caller is `pub(crate)` —
//!   `handlers/admin/mod.rs`, `admin_api.rs`, `handlers/admin/request/provider/oauth.rs`,
//!   `provider/routes.rs` and the integration tests.
//!
//! The OAuth *routes* are dispatched from
//! [`dispatch::maybe_build_local_admin_provider_oauth_response`], called by
//! `provider/routes.rs` inside the family's one dispatcher.

pub(crate) mod provisioning;
pub(crate) mod quota;
pub(crate) mod runtime;

#[cfg(test)]
pub(crate) use aether_admin_provider::oauth::dispatch;
