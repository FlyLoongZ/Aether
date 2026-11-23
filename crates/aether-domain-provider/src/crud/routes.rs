//! The `providers_manage` dispatcher.
//!
//! The route-family check and the order of the four groups are properties of this
//! module, not of the process. The app keeps an unreachable copy that delegates
//! here; it still compiles and is never called.

use crate::crud::{delete_task, pool, reads, writes};
use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

/// Dispatch one request into the provider CRUD family.
///
/// `None` means "not mine"; the app's `provider::routes` tries the next family. The error is
/// `ContractError`, which the app's shim converts once.
pub async fn maybe_build_local_admin_providers_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("providers_manage") {
        return Ok(None);
    }

    let route_kind = decision.route_kind.as_deref();

    if let Some(response) = writes::maybe_build_local_admin_provider_writes_response(
        state,
        request_context,
        request_body,
        route_kind,
    )
    .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        reads::maybe_build_local_admin_provider_reads_response(state, request_context, route_kind)
            .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) = delete_task::maybe_build_local_admin_provider_delete_task_response(
        state,
        request_context,
        route_kind,
    )
    .await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        pool::maybe_build_local_admin_provider_pool_response(state, request_context, route_kind)
            .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}
