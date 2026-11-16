pub(crate) use crate::handlers::admin::{
    admin_provider_ops_local_action_response, admin_provider_pool_config,
    create_provider_oauth_catalog_key, execute_admin_system_import_exclusively,
    find_duplicate_provider_oauth_key, maybe_build_local_admin_response,
    provider_oauth_maintenance_endpoint_for_provider, provider_quota_refresh_endpoint_for_provider,
    provider_type_supports_quota_refresh, reconcile_admin_fixed_provider_template_endpoints,
    refresh_provider_oauth_account_state_after_update, refresh_provider_pool_quota_locally,
    store_admin_provider_ops_balance_cache, update_existing_provider_oauth_catalog_key,
    AdminStatsTimeRange, AdminSystemImportLockError, SystemExportMode,
};

#[cfg(test)]
pub(crate) use crate::handlers::admin::system::{
    release_admin_system_import_lease, try_acquire_admin_system_import_lease,
};
use crate::handlers::admin::{
    admin_stats_bad_request_response as admin_stats_bad_request_response_impl,
    parse_bounded_u32 as parse_bounded_u32_impl, round_to as round_to_impl,
};
use axum::{body::Body, response::Response};

use crate::{AppState, GatewayError};

pub(crate) use aether_admin_api::AdminRequestContext;

/// The admin handler surface's view of the gateway state.
///
/// Aliased here rather than in `handlers::admin::request` so that a family
/// asking for the host handle does not import from a sibling family.
pub(crate) type AdminAppState<'a> = aether_admin_api::AdminAppState<'a, AppState>;
pub(crate) type AdminRouteRequest<'a> = aether_admin_api::AdminRouteRequest<'a, AppState>;
pub(crate) type AdminRouteResult = aether_admin_api::AdminRouteResult<GatewayError>;

pub(crate) async fn build_admin_endpoint_health_status_payload(
    state: &AdminAppState<'_>,
    lookback_hours: u64,
) -> Option<serde_json::Value> {
    crate::handlers::admin::build_admin_endpoint_health_status_payload(state, lookback_hours).await
}

pub(crate) fn admin_stats_bad_request_response(detail: String) -> Response<Body> {
    admin_stats_bad_request_response_impl(detail)
}

pub(crate) fn parse_bounded_u32(
    field: &str,
    value: &str,
    min: u32,
    max: u32,
) -> Result<u32, String> {
    parse_bounded_u32_impl(field, value, min, max)
}

pub(crate) fn round_to(value: f64, decimals: u32) -> f64 {
    round_to_impl(value, decimals)
}
