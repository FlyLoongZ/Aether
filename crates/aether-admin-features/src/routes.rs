//! The family's single entry point.

use aether_admin_api::{AdminRouteRequest, AdminRouteResult};
use aether_contracts::ContractError;

use crate::host::FeaturesHost;
use crate::{background_tasks, gemini_files};

/// Dispatch one admin request into the features family.
///
/// `None` means "not mine"; the caller tries the next family. The error is
/// [`ContractError`] rather than the app's, which is why the app's shim converts
/// once with `ContractError::from`.
///
/// The two families are tried in the order the app had them: background tasks
/// first, then Gemini files. Neither entry point can claim a request the other
/// one owns — the first keys off `route_family == "tasks_manage"`, the second off
/// `route_family == "gemini_files_manage"` — so the order is only a tie-breaker
/// for a request that names neither kind.
pub async fn maybe_build_local_admin_features_response<H: FeaturesHost + ?Sized>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult<ContractError> {
    if let Some(response) = background_tasks::maybe_build_local_admin_background_tasks_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = gemini_files::maybe_build_local_admin_gemini_files_response(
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
