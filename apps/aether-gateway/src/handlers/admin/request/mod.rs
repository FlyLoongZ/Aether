//! Admin handler vocabulary, and the admin-side extensions it hangs on the host.
//!
//! This module is no longer a hub. Its *types* live in `aether-admin-api` and
//! are pinned here to this process:
//!
//! * `AdminAppState` — `aether_admin_api::AdminAppState<'a, AppState>`;
//! * `AdminRouteRequest` — `aether_admin_api::AdminRouteRequest<'a, AppState>`;
//! * `AdminRequestContext` / `AdminRouteResult` — re-exported from the crate.
//!
//! Its *behaviour* is the admin extensions to `AppState`: the methods a
//! payload builder or a route family needs on top of the process handle. They
//! are declared as `impl AppState` blocks in the family files below, because an
//! inherent impl through the `AdminAppState` alias would be `E0116`. A caller
//! holding an `AdminAppState<'_>` reaches them the same way it reaches the
//! host's own methods — through the handle's `Deref<Target = AppState>` — so no
//! call site changed when the type moved out of this crate.
//!
//! The one-line forwards that used to live here (277 of the 446 methods) are
//! gone: they only restated an `AppState` method, and `Deref` now finds that
//! method directly. What remains (169 methods) is the part that is genuinely
//! admin-side.

mod capabilities;
mod context;
mod endpoint;
mod features;
mod models;
mod observability;
mod provider;
mod provider_oauth;
mod route_request;
mod state;
mod system;
mod users;
pub(crate) use self::context::AdminRequestContext;
pub(crate) use self::provider_oauth::{
    admin_provider_oauth_template, admin_provider_oauth_template_types,
    is_fixed_provider_type_for_admin_oauth, AdminGatewayProviderTransportSnapshot,
    AdminKiroAuthConfig, AdminKiroRequestAuth, AdminLocalOAuthRefreshError,
    AdminProviderOAuthTemplate,
};

pub(crate) use self::route_request::AdminRouteRequest;
pub(crate) use self::state::{AdminAppState, AdminRouteResult};
pub(crate) use self::system::SystemExportMode;
