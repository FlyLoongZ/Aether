pub(crate) use crate::handlers::admin::{
    admin_provider_ops_local_action_response, admin_provider_pool_config,
    execute_admin_system_import_exclusively, provider_oauth_maintenance_endpoint_for_provider,
    provider_quota_refresh_endpoint_for_provider, provider_type_supports_quota_refresh,
    reconcile_admin_fixed_provider_template_endpoints, refresh_provider_pool_quota_locally,
    store_admin_provider_ops_balance_cache, AdminSystemImportLockError, SystemExportMode,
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
