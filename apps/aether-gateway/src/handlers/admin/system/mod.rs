//! The admin system family: a thin shim over `aether-domain-system`.
//!
//! [`host`] is `impl SystemHost for AppState`, the single place that says this
//! process is the system host, plus the family tests that construct an `AppState`.
//! [`routes`] holds the dispatch order, because this family's dispatcher chains
//! into three other admin families at fixed positions. The re-exports below keep
//! the `crate::handlers::admin::system::…` call sites.
//!
//! `handlers/admin/request/system/` holds no `AppState` methods. Its methods are free
//! functions in the crate, because each had exactly one caller.

mod host;
mod routes;

pub(super) use self::routes::maybe_build_local_admin_system_response;
#[cfg(test)]
pub(crate) use aether_domain_system::import_lock::{
    release_admin_system_import_lease, try_acquire_admin_system_import_lease,
};
pub(crate) use aether_domain_system::{
    execute_admin_system_import_exclusively, AdminSystemImportLockError,
};
