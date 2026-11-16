//! The seven `/api/admin/endpoints/keys/**` mutations.
//!
//! Order matters: `update` and `delete` both match `/api/admin/endpoints/keys/{id}`
//! and differ only by method; `batch` owns the one literal sub-path; the three suffix
//! routes are disjoint but are tried before `create` so that a `POST .../keys` with a
//! suffix cannot be mistaken for a key creation. `create` is last because it matches
//! a prefix-and-suffix pair rather than a route kind's own path.
//!
//! `bad_request_response`, `not_found_response` and `conflict_response` come from
//! `super::responses`.

mod batch;
mod codex_reset_credit;
mod create;
mod delete;
mod oauth_invalid;
mod reset_cycle_stats;
mod update;

use crate::host::ProviderHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

pub(super) async fn maybe_handle<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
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
        oauth_invalid::maybe_handle(state, request_context, request_body).await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        reset_cycle_stats::maybe_handle(state, request_context, request_body).await?
    {
        return Ok(Some(response));
    }
    if let Some(response) =
        codex_reset_credit::maybe_handle(state, request_context, request_body).await?
    {
        return Ok(Some(response));
    }
    if let Some(response) = create::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    Ok(None)
}
