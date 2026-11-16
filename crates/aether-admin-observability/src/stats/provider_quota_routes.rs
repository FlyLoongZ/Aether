use crate::host::ObservabilityHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_admin_values::observability::stats::{
    admin_stats_provider_quota_usage_empty_response,
    build_admin_stats_provider_quota_usage_response,
};
use aether_contracts::ContractError;
use axum::{body::Body, http, response::Response};
use chrono::Utc;

pub async fn maybe_build_local_admin_stats_provider_quota_response<
    H: ObservabilityHost + ?Sized,
>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Option<Response<Body>>, ContractError> {
    if request_context.route_kind() != Some("provider_quota_usage")
        || request_context.method() != http::Method::GET
        || !matches!(
            request_context.path(),
            "/api/admin/stats/providers/quota-usage" | "/api/admin/stats/providers/quota-usage/"
        )
    {
        return Ok(None);
    }

    if !state.data().has_provider_catalog_reader() {
        return Ok(Some(admin_stats_provider_quota_usage_empty_response()));
    }

    let providers = state.list_provider_catalog_providers(false).await?;
    Ok(Some(build_admin_stats_provider_quota_usage_response(
        &providers,
        Utc::now(),
    )))
}
