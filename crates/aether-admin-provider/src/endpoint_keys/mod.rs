//! `/api/admin/endpoints/**` — the provider-key routes.
//!
//! Eleven route kinds, tried in three groups and in this order: `reads` (the grouped-by-format
//! view, the reveal and export documents, the two listings); `mutations` (create, update,
//! delete, batch-delete, clear-oauth-invalid, reset-cycle-stats, consume-codex-reset-credit);
//! `quota` (the per-provider quota refresh, which re-reconciles a fixed-type provider first
//! when the template's endpoint is missing).
//!
//! The family needs two host shapes only, and neither is a plain data-layer forward: reads that open an
//! envelope, and writes that invalidate caches. `pool_scores` carries the crate's one pool-score
//! seed, because that seed is written entirely in terms of the data-layer forwards and a pure builder, so it
//! does not go on the trait; `request::tasks`'s batch update reaches it through this module.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    response::Response,
};

use crate::host::ProviderHost;

mod mutations;
pub(crate) mod pool_scores;
mod quota;
mod reads;
mod responses;

/// Dispatch one `/api/admin/endpoints/keys/**` request.
///
/// `None` means "not mine"; the app's `provider::routes` tries the next family.
pub async fn maybe_build_local_admin_endpoints_keys_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    if let Some(response) = reads::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = mutations::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    if let Some(response) = quota::maybe_handle(state, request_context, request_body).await? {
        return Ok(Some(response));
    }

    Ok(None)
}
