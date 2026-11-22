//! This process's side of `aether-admin-api`.
//!
//! Two jobs, both of them "`AppState` is this crate's host": the aliases that pin the generic
//! surface to `AppState`, and `impl AdminDataAccess for AppState`, the data-state lane the
//! public and backup host traits require. `impl AdminHostCore for AppState` lives next to the
//! admin handlers (`handlers/admin/request/state.rs`) because it is one forwarding line per
//! data-layer operation the admin routes call.

pub(crate) use crate::handlers::admin::{
    execute_admin_system_import_exclusively, AdminSystemImportLockError,
};

#[cfg(test)]
pub(crate) use crate::handlers::admin::system::{
    release_admin_system_import_lease, try_acquire_admin_system_import_lease,
};

use crate::{AppState, GatewayError};

#[cfg(test)]
pub(crate) use aether_admin_api::AdminRequestContext;

/// The admin handler surface's view of the gateway state.
///
/// Aliased here rather than in `handlers::admin::request` so that a family
/// asking for the host handle does not import from a sibling family.
pub(crate) type AdminAppState<'a> = aether_admin_api::AdminAppState<'a, AppState>;
pub(crate) type AdminRouteRequest<'a> = aether_admin_api::AdminRouteRequest<'a, AppState>;
pub(crate) type AdminRouteResult = aether_admin_api::AdminRouteResult<GatewayError>;

/// The data-state lane the non-admin families speak.
///
/// `AdminHostCore` names the admin routes' data-layer operations one method at a time and
/// deliberately hands out no data state, so this is not one of its supertraits: only
/// `aether-public-auth`'s `PublicAuthHost` (and through it the other public families) and
/// `aether-gateway-backup`'s `BackupHost` require it. Those routes are written in
/// `state.data().<x>(..)` and are not part of the admin surface, so narrowing them is a
/// separate job.
impl aether_admin_api::AdminDataAccess for AppState {
    fn data(&self) -> &aether_admin_api::AdminData {
        aether_admin_api::AdminData::from_ref(self.data.as_ref())
    }
}
