//! `POST /api/admin/endpoints/keys/batch-delete` — delete up to 100 keys.
//!
//! The response is per-item, so the route reports what it could not do rather than
//! failing the batch: an id that does not exist and a delete CAS that missed both
//! land in `failed` with the same sentence, and the counts are the console's
//! summary line.
//!
//! Ordering note: the found ids are collected into a `BTreeSet` before deleting, so
//! the deletes run in sorted order rather than in request order. That is the app's
//! behaviour, carried over unchanged — the `failed` list is appended to after the
//! sort, so its order is "missing ids first, then the ones whose delete missed".

use crate::endpoint_keys::responses::bad_request_response;
use crate::host::ProviderHost;
use crate::shared::payloads::AdminProviderKeyBatchDeleteRequest;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::collections::BTreeSet;

pub(super) async fn maybe_handle<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("endpoints_manage")
        || decision.route_kind.as_deref() != Some("batch_delete_keys")
        || request_context.method() != http::Method::POST
        || request_context.path() != "/api/admin/endpoints/keys/batch-delete"
    {
        return Ok(None);
    }

    let Some(request_body) = request_body else {
        return Ok(Some(bad_request_response("请求体不能为空")));
    };
    let payload = match serde_json::from_slice::<AdminProviderKeyBatchDeleteRequest>(request_body) {
        Ok(payload) => payload,
        Err(_) => return Ok(Some(bad_request_response("请求体必须是合法的 JSON 对象"))),
    };
    if payload.ids.len() > 100 {
        return Ok(Some(bad_request_response("ids 最多 100 个")));
    }
    if payload.ids.is_empty() {
        return Ok(Some(
            Json(json!({
                "success_count": 0,
                "failed_count": 0,
                "failed": []
            }))
            .into_response(),
        ));
    }

    let found_keys = state
        .read_provider_catalog_keys_by_ids(&payload.ids)
        .await?;
    let found_ids = found_keys
        .iter()
        .map(|key| key.id.clone())
        .collect::<BTreeSet<_>>();
    let mut failed = payload
        .ids
        .iter()
        .filter(|key_id| !found_ids.contains(*key_id))
        .map(|key_id| json!({ "id": key_id, "error": "not found" }))
        .collect::<Vec<_>>();

    let mut success_count = 0usize;
    for key_id in found_ids {
        if state.delete_provider_catalog_key(&key_id).await? {
            success_count += 1;
        } else {
            failed.push(json!({ "id": key_id, "error": "not found" }));
        }
    }

    Ok(Some(
        Json(json!({
            "success_count": success_count,
            "failed_count": failed.len(),
            "failed": failed,
        }))
        .into_response(),
    ))
}
