//! The family's single dispatcher.
//!
//! The order is the app's: the two `model_catalog_manage` /
//! `model_external_manage` routes first (they own exact paths), then the
//! `global_models_manage` tree. Both halves match on `route_family` and
//! `route_kind` from the control plane's decision, never on the path alone, so a
//! path this family does not own falls through to the next family.

use crate::catalog_routes::maybe_build_local_admin_model_catalog_response;
use crate::global_models::maybe_build_local_admin_global_models_response;
use crate::host::ModelHost;
use aether_admin_api::{AdminRouteRequest, AdminRouteResult};

pub async fn maybe_build_local_admin_model_response<H>(
    request: AdminRouteRequest<'_, H>,
) -> AdminRouteResult
where
    H: ModelHost,
{
    if let Some(response) = maybe_build_local_admin_model_catalog_response(
        &request.state(),
        &request.request_context(),
        request.request_body(),
    )
    .await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = maybe_build_local_admin_global_models_response(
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
