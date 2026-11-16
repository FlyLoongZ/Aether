//! The admin feature family: a thin shim over `aether-admin-features`.
//!
//! [`host`] is `impl FeaturesHost for AppState`, the single place that says this
//! process is the features host. The re-export below keeps the call site in
//! `handlers/admin/routes.rs`.
//!
//! The family's dispatcher has no ordering to preserve: nothing else chains into
//! it, and it chains into nothing.

mod host;

pub(super) use aether_admin_features::maybe_build_local_admin_features_response;
