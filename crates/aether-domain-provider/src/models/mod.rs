//! `/api/admin/providers/{id}/models` — the provider-model CRUD surface.
//!
//! Nine route kinds under one family (`provider_models_manage`), tried in a fixed
//! order: list, detail, create, update, delete, batch, available-source, assign-global,
//! import. Order matters at three points: `/models` is both the list (`GET`) and the
//! create (`POST`), `/models/batch` ends in `/models`'s sibling path, and
//! `assign-global-models` / `import-from-upstream` are suffixes of the provider path.
//!
//! Every handler asks the host for validated records and writes them through
//! [`ProviderHost`](crate::host::ProviderHost); the model-write orchestration (name
//! uniqueness, global-model resolution, patch application) still lives in the app.

mod assign_global;
mod available_source;
mod batch;
mod create;
mod delete;
mod detail;
mod import;
mod list;
mod payloads;
mod update;

use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::body::{Body, Bytes};
use axum::http::Response;

pub async fn maybe_build_local_admin_provider_models_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    if request_context.route_family() != Some("provider_models_manage") {
        return Ok(None);
    }

    if let Some(response) = list::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = detail::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = create::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = update::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = delete::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = batch::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) =
        available_source::maybe_handle(state, request_context, request_body).await?
    {
        return Ok(Some(response));
    }

    if let Some(response) =
        assign_global::maybe_handle(state, request_context, request_body).await?
    {
        return Ok(Some(response));
    }

    if let Some(response) = import::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    Ok(None)
}
