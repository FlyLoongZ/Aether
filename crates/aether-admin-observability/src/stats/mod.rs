use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{body::Body, response::Response};

use crate::host::ObservabilityHost;

mod analytics_routes;
mod cost_routes;
mod leaderboard;
mod leaderboard_routes;
mod provider_quota_routes;
mod range;
pub(crate) use self::range::{resolve_admin_usage_time_range, resolve_usage_time_bounds};
pub(crate) use aether_domain_values::observability::stats::{round_to, AdminStatsTimeRange};

pub async fn maybe_build_local_admin_stats_response<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Option<Response<Body>>, ContractError> {
    if request_context.route_family() != Some("stats_manage") {
        return Ok(None);
    }

    if let Some(response) =
        provider_quota_routes::maybe_build_local_admin_stats_provider_quota_response(
            state,
            request_context,
        )
        .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) =
        analytics_routes::maybe_build_local_admin_stats_analytics_response(state, request_context)
            .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) =
        cost_routes::maybe_build_local_admin_stats_cost_response(state, request_context).await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = leaderboard_routes::maybe_build_local_admin_stats_leaderboard_response(
        state,
        request_context,
    )
    .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}
