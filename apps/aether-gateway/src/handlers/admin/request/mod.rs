//! Admin handler vocabulary, and the admin-side extensions it hangs on the host.
//!
//! The types live in `aether-admin-api` and are pinned here to this process:
//! `AdminAppState` is `aether_admin_api::AdminAppState<'a, AppState>`,
//! `AdminRouteRequest` is `aether_admin_api::AdminRouteRequest<'a, AppState>`, and
//! `AdminRequestContext` / `AdminRouteResult` are re-exported from the crate.
//!
//! The behaviour is the admin extensions to `AppState`: the methods a payload builder
//! or a route family needs on top of the process handle. They are declared as
//! `impl AppState` blocks in the family files below, because an inherent impl through
//! the `AdminAppState` alias would be `E0116`. A caller holding an `AdminAppState<'_>`
//! reaches them through the handle's `Deref<Target = AppState>`.

mod capabilities;
mod models;
mod observability;
mod provider;
mod state;
mod system;

pub(crate) use aether_admin_api::AdminRequestContext;

pub(crate) use self::state::{AdminAppState, AdminRouteResult};
pub(crate) use crate::admin_api::AdminRouteRequest;
