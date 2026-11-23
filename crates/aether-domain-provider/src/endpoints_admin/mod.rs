//! `/api/admin/endpoints/**` — the endpoint routes (as opposed to the key routes).
//!
//! Seven route kinds, tried in this order: create, update, delete, list, detail, rules-reveal,
//! default-body-rules. The order matters for the two pairs sharing a path prefix: `update` and
//! `delete` both match `/api/admin/endpoints/{id}`, `list` and `create` both match
//! `/api/admin/endpoints/providers/{id}/endpoints`, so the two `GET`s are tried after the writes.
//!
//! The record builders are capabilities rather than functions because they are the largest
//! nearly-pure bodies left in the app's `request/provider/` tree: they own the "fixed-type
//! providers cannot have hand-written endpoints" refusal, the `max_retries` range, base-URL
//! normalization, the `openai:search` stream policy, the Anthropic profile validation and the
//! fixed-type override ledger.

use crate::host::ProviderHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

mod create;
mod defaults;
mod delete;
mod detail;
mod extractors;
mod list;
pub mod payloads;
mod reads;
mod reveal;
mod support;
mod update;

/// Dispatch one `/api/admin/endpoints/**` request that the key routes did not claim.
///
/// `None` means "not mine"; the app's `handlers/admin/endpoint/routes.rs` is the only
/// caller and answers `404` for it.
pub async fn maybe_build_local_admin_endpoints_routes_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    if let Some(response) = create::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = update::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = delete::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = list::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = detail::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = reveal::maybe_handle(state, request_context).await? {
        return Ok(Some(response));
    }

    if let Some(response) = defaults::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    Ok(None)
}
