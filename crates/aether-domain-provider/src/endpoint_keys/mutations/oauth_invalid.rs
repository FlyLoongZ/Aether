//! `POST /api/admin/endpoints/keys/{id}/clear-oauth-invalid` — drop the marker.
//!
//! The marker (`oauth_invalid_at` + `oauth_invalid_reason`) is what an operator
//! clears after fixing a credential by hand. That is not a single row update:
//! [`ProviderHost::clear_provider_catalog_key_oauth_invalid_marker`] also re-syncs
//! the key's `status_snapshot` and drops the transport and OAuth runtime caches, so
//! the request path stops reporting the key as invalid without another write.
//!
//! A key with no marker answers `无需清除` without writing. The write is idempotent,
//! but repeated clicks on a healthy key would each invalidate the runtime caches.
//!
//! [`ProviderHost::clear_provider_catalog_key_oauth_invalid_marker`]: crate::host::ProviderHost::clear_provider_catalog_key_oauth_invalid_marker

use crate::endpoint_keys::responses::not_found_response;
use crate::host::ProviderHost;
use crate::shared::paths::admin_clear_oauth_invalid_key_id;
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
        || decision.route_kind.as_deref() != Some("clear_oauth_invalid")
        || request_context.method() != http::Method::POST
        || !request_context
            .path()
            .starts_with("/api/admin/endpoints/keys/")
        || !request_context.path().ends_with("/clear-oauth-invalid")
    {
        return Ok(None);
    }

    let Some(key_id) = admin_clear_oauth_invalid_key_id(request_context.path()) else {
        return Ok(Some(not_found_response("Key 不存在")));
    };
    let Some(key) = state
        .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Some(not_found_response(format!("Key {key_id} 不存在"))));
    };
    let has_invalid_marker = key.oauth_invalid_at.is_some()
        || key
            .oauth_invalid_reason
            .as_deref()
            .map(str::trim)
            .is_some_and(|value| !value.is_empty());
    if !has_invalid_marker {
        return Ok(Some(
            Json(json!({
                "message": "该 Key 当前无失效标记，无需清除"
            }))
            .into_response(),
        ));
    }
    state
        .clear_provider_catalog_key_oauth_invalid_marker(&key_id)
        .await?;
    Ok(Some(
        Json(json!({
            "message": "已清除 OAuth 失效标记"
        }))
        .into_response(),
    ))
}
