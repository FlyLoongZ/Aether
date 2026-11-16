//! Reads first, then writes: a `GET` can never be shadowed by a write route, and
//! the two halves own disjoint `route_kind`s anyway.

mod reads;
mod shared;
mod writes;

use crate::host::ModelHost;
use aether_admin_api::{AdminAppState, AdminRequestContext, AdminRouteResult};
use axum::body::Bytes;

pub(crate) async fn maybe_build_local_admin_global_models_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> AdminRouteResult
where
    H: ModelHost,
{
    if let Some(response) =
        reads::maybe_build_local_admin_global_models_read_response(state, request_context).await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = writes::maybe_build_local_admin_global_models_write_response(
        state,
        request_context,
        request_body,
    )
    .await?
    {
        return Ok(Some(response));
    }

    Ok(None)
}
