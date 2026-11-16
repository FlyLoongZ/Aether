//! The admin model family: a thin shim over `aether-admin-model`.
//!
//! [`host`] is `impl ModelHost for AppState`, the single place that says this
//! process is the model host. The re-exports below keep the call sites that may not
//! be edited: the two admin dispatchers, the mutation lock that serialises the
//! system family's config import against this family's `PUT`, the proxy-selector
//! config key, and the `cfg(test)` seam in `handlers/admin/mod.rs`.
//!
//! Two of them are `#[cfg(test)]`-only because `handlers/admin/mod.rs` gates its own
//! re-export the same way; an unconditional one would be an unused import in every
//! release build. The items themselves are unconditional in the crate, since a
//! dependent crate's `cfg(test)` is invisible to this binary's test build.

mod host;

pub(super) use aether_admin_model::catalog_routes::maybe_build_local_admin_model_catalog_response;
pub(super) use aether_admin_model::external_cache::{
    acquire_admin_external_models_config_mutation_lock,
    release_admin_external_models_config_mutation_lock,
};
#[cfg(test)]
pub(crate) use aether_admin_model::external_cache::{
    set_admin_external_models_source_url_for_tests, ADMIN_EXTERNAL_MODELS_CONFIG_MUTATION_LOCK_KEY,
};
pub(super) use aether_admin_model::routes::maybe_build_local_admin_model_response;
