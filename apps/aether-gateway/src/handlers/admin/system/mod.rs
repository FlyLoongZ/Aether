//! The admin system family: a thin shim over `aether-admin-system`.
//!
//! Everything this module used to own — 9,087 lines of settings, config,
//! export/import, self-update, module registry, proxy nodes, management tokens,
//! adaptive RPM, email templates and maintenance routes — now lives in
//! [`aether_admin_system`]. What is left here is the only part that has to know
//! about this process:
//!
//! * [`host`] — `impl SystemHost for AppState`, the single place that says "this
//!   process is the system host", plus the family tests that construct an
//!   `AppState`;
//! * [`routes`] — the dispatch *order*, because this family's dispatcher chains
//!   into three other admin families at fixed positions;
//! * the re-exports below, so `crate::handlers::admin::system::…` and
//!   `crate::handlers::admin::system::shared::…` call sites did not move.
//!
//! Four sibling files left `handlers/admin/request/system/` entirely
//! (`adaptive`, `modules`, `proxy_nodes`, `templates`): every method in them had
//! exactly one caller — the routes that moved — so they are now free functions in
//! the crate rather than `AppState` extensions.
//!
//! # The `shared` module
//!
//! It survives only as a path. Two of the crate's modules are re-exported under
//! their old names because the config **import** side (which stayed in the app)
//! still spells `crate::handlers::admin::system::shared::configs::…` and
//! `…::shared::export::…`.

mod host;
mod routes;

/// The two crate modules the config import/export side still addresses by their
/// old path.
pub(super) mod shared {
    pub(crate) use aether_admin_system::configs;
    pub(crate) use aether_admin_system::export;
}

pub(super) use self::routes::maybe_build_local_admin_system_response;
#[cfg(test)]
pub(crate) use aether_admin_system::import_lock::{
    release_admin_system_import_lease, try_acquire_admin_system_import_lease,
};
pub(crate) use aether_admin_system::{
    execute_admin_system_import_exclusively, AdminSystemImportLockError,
};
