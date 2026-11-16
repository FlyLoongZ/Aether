//! The family's single entry point.

use aether_admin_api::{AdminRouteRequest, AdminRouteResult};
use aether_contracts::ContractError;

use crate::host::ObservabilityHost;
use crate::{monitoring, overview, stats, usage};

/// Dispatch one admin request into the observability family.
///
/// `None` means "not mine"; the caller tries the next family. The error is
/// [`ContractError`] rather than the app's, which is why the app's shim converts
/// once with `ContractError::from`.
pub async fn maybe_build_local_admin_observability_response<H: ObservabilityHost + ?Sized>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult<ContractError> {
    if let Some(response) =
        overview::maybe_build_overview_response(&request.state(), &request.request_context())
            .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        stats::maybe_build_local_admin_stats_response(&request.state(), &request.request_context())
            .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = monitoring::maybe_build_local_admin_monitoring_response(
        &request.state(),
        &request.request_context(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = usage::maybe_build_local_admin_usage_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}
