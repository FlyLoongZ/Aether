//! `/api/admin/pool`: a shim over `aether_admin_provider::pool_admin`.
//!
//! The glob re-export keeps the import sites above this family working
//! unchanged: `handlers/admin/system/routes.rs` and the control tests read
//! `maybe_build_local_admin_pool_response`, and
//! `handlers/admin/request/provider/tasks.rs` reads `admin_provider_pool_config`.
//!
//! Both entry points take `AdminAppState<'_, H>` and the app pins `H = AppState`
//! through `admin_api::AdminAppState`, so the call sites did not change either;
//! `?` converts the crate's `ContractError` through the app's `From` impl.

pub(crate) use aether_admin_provider::pool_admin::*;
