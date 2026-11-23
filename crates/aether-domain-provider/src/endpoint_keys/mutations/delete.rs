//! `DELETE /api/admin/endpoints/keys/{id}` — remove one key.
//!
//! Two reads and a write, and the first read is not redundant: the delete
//! capability answers `false` both for "never existed" and for "someone else
//! deleted it in the last millisecond", and the console tells those apart by which
//! `404` it got. Reading first pins the failure to the caller's own request.
//!
//! `delete_provider_catalog_key` is the wave-4b capability: the row, its pool-score
//! member, and the routing caches — a key that is gone must not keep contributing a
//! score to the scheduler.

use crate::endpoint_keys::responses::not_found_response;
use crate::host::ProviderHost;
use crate::shared::paths::admin_update_key_id;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(super) async fn maybe_handle<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    _request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("endpoints_manage")
        || decision.route_kind.as_deref() != Some("delete_key")
        || request_context.method() != http::Method::DELETE
        || !request_context
            .path()
            .starts_with("/api/admin/endpoints/keys/")
    {
        return Ok(None);
    }

    let Some(key_id) = admin_update_key_id(request_context.path()) else {
        return Ok(Some(not_found_response("Key 不存在")));
    };
    let Some(_existing_key) = state
        .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Some(not_found_response(format!("Key {key_id} 不存在"))));
    };
    if !state.delete_provider_catalog_key(&key_id).await? {
        return Ok(Some(not_found_response(format!("Key {key_id} 不存在"))));
    }

    Ok(Some(
        Json(json!({
            "message": format!("Key {key_id} 已删除")
        }))
        .into_response(),
    ))
}
