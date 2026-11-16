//! The public (non-admin) route families and their local answers.
//!
//! Three modules are the app's own boundary and stay: `support` is the `public_support`
//! route-class switch that `route_dispatch.rs` calls and `handlers/proxy/` imports
//! `enforce_admin_auth_ip_rate_limit` from, `ai_public` holds the re-export plus the
//! stateless-policy envelope tests, and `system_modules_helpers` is a re-export shim.
//!
//! The rest moved to `aether-public-catalog`: `ai_public`, `catalog_helpers` and
//! `system_modules`. The re-export list below is the app's only spelling of those names
//! (`handlers/admin/request/observability.rs` and `handlers/public/support.rs` both read
//! it). Each is a `use`, not a wrapper: every entry point is generic over the host, so
//! `&AppState` still resolves.

mod ai_public;
pub(crate) mod support;
pub(crate) mod system_modules_helpers;

pub(crate) use self::ai_public::maybe_build_local_ai_public_response;
pub(crate) use self::system_modules_helpers::{
    build_public_auth_modules_status_payload, build_public_user_modules_status_payload,
};
pub(crate) use aether_public_catalog::catalog_helpers::{
    build_api_format_health_monitor_payload, build_model_health_monitor_payload,
    build_provider_health_monitor_payload, build_related_health_monitor_payload,
    ApiFormatHealthMonitorOptions, HealthMonitorRelationDimension, ModelHealthMonitorOptions,
};
