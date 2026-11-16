//! The admin model family: a thin shim over `aether-admin-model`.
//!
//! Every line that used to be here — `handlers/admin/model/**`, 3,163 lines across
//! 21 files, plus `handlers/admin/request/models.rs`'s 542 — now lives in
//! [`aether_admin_model`]. What is left is the only part that has to know about this
//! process:
//!
//! * [`host`] — `impl ModelHost for AppState`, the single place that says "this
//!   process is the model host". It is seven methods, because
//!   [`ModelHost`](aether_admin_model::host::ModelHost) extends
//!   the provider family's `ProviderHost` and reuses nine capabilities from there.
//! * the five re-exports below, so the call sites this wave may not edit kept their
//!   spelling:
//!   * `handlers/admin/routes.rs` — the family dispatcher;
//!   * `handlers/admin/system/routes.rs` — the catalogue route, which is chained
//!     into the *system* dispatcher at a fixed position;
//!   * `handlers/admin/system/host.rs` — the mutation lock, which the system family
//!     uses to serialise its config import against the model family's `PUT`;
//!   * `handlers/admin/request/system/import.rs` — the proxy-selector config key,
//!     which the config importer treats as sensitive;
//!   * `handlers/admin/mod.rs` — the test seam, under the same `cfg(test)` it always
//!     had.
//!
//! Two of the re-exports are `#[cfg(test)]`-only. That is not a stylistic choice:
//! `handlers/admin/mod.rs` gates its own re-export of them with `#[cfg(test)]`
//! (only the unit tests take the mutation lease by hand and point the fetcher at a
//! loopback server), so an unconditional re-export here would be an unused import in
//! every release build. The items themselves are unconditional in the crate — a
//! dependent crate's `cfg(test)` is invisible to this binary's test build, which is
//! exactly why `external_cache` documents them as a test seam rather than gating
//! them.
//!
//! The rest of the old module tree (`catalog_routes`, `external_cache`, `global`,
//! `global_models`, `payloads`, `routing`, `write`, `shared`) is now addressed as
//! `aether_admin_model::…` from inside the crate, so it has no app-side path left.
//! `handlers/admin/request/models.rs` survives as an `impl AppState` shim for the
//! same reason: three files that may not be edited still call those methods by name.

mod host;

pub(super) use aether_admin_model::catalog_routes::maybe_build_local_admin_model_catalog_response;
pub(super) use aether_admin_model::external_cache::{
    acquire_admin_external_models_config_mutation_lock,
    release_admin_external_models_config_mutation_lock,
    ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY,
};
#[cfg(test)]
pub(crate) use aether_admin_model::external_cache::{
    set_admin_external_models_source_url_for_tests, ADMIN_EXTERNAL_MODELS_CONFIG_MUTATION_LOCK_KEY,
};
pub(super) use aether_admin_model::routes::maybe_build_local_admin_model_response;
