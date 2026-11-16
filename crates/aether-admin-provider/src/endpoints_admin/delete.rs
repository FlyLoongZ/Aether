//! `DELETE /api/admin/endpoints/{id}` — remove one endpoint.
//!
//! Deleting an endpoint also repairs the keys that named it: an explicit `api_formats` list on
//! a key is the effective format set the scheduler reads, so every key of the provider that
//! lists the deleted format loses it first; `affected_keys_count` counts the repairs.
//!
//! Keys first, endpoint second: a crash between the two leaves an endpoint nobody can route to,
//! which the next delete removes. The reverse order would leave keys naming a missing endpoint.
//!
//! `ProviderHost::update_provider_catalog_key` seals the row, writes it, drops the routing
//! caches and prunes an inactive key's pool-score member. `Ok(None)` is no catalog writer.

use super::extractors::admin_endpoint_id;
use super::support::build_admin_endpoints_data_unavailable_response;
use crate::host::ProviderHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_admin_values::provider::endpoints::key_api_formats_without_entry;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

/// The instant form of the caller's injected `now`.
fn now_instant(now_unix_secs: u64) -> chrono::DateTime<chrono::Utc> {
    i64::try_from(now_unix_secs)
        .ok()
        .and_then(|secs| chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0))
        .unwrap_or_else(chrono::Utc::now)
}

pub(super) async fn maybe_handle<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    _request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() != Some("endpoints_manage")
        || decision.route_kind.as_deref() != Some("delete_endpoint")
        || request_context.method() != http::Method::DELETE
        || !request_context.path().starts_with("/api/admin/endpoints/")
    {
        return Ok(None);
    }

    if !state.data().has_provider_catalog_reader() || !state.data().has_provider_catalog_writer() {
        return Ok(Some(build_admin_endpoints_data_unavailable_response()));
    }

    let Some(endpoint_id) = admin_endpoint_id(request_context.path()) else {
        return Ok(Some(
            (
                http::StatusCode::NOT_FOUND,
                Json(json!({ "detail": "Endpoint 不存在" })),
            )
                .into_response(),
        ));
    };
    let Some(existing_endpoint) = state
        .read_provider_catalog_endpoints_by_ids(std::slice::from_ref(&endpoint_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Some(
            (
                http::StatusCode::NOT_FOUND,
                Json(json!({ "detail": format!("Endpoint {endpoint_id} 不存在") })),
            )
                .into_response(),
        ));
    };
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let keys = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(
            &existing_endpoint.provider_id,
        ))
        .await
        .unwrap_or_default();
    let mut affected_keys_count = 0usize;
    for key in keys {
        let Some(updated_formats) =
            key_api_formats_without_entry(&key, existing_endpoint.api_format.as_str())
        else {
            continue;
        };
        let mut updated_key = key.clone();
        updated_key.api_formats = Some(serde_json::Value::Array(
            updated_formats
                .into_iter()
                .map(serde_json::Value::String)
                .collect(),
        ));
        updated_key.updated_at = Some(now_instant(now_unix_secs));
        if state
            .update_provider_catalog_key(&updated_key)
            .await?
            .is_none()
        {
            return Ok(Some(build_admin_endpoints_data_unavailable_response()));
        }
        affected_keys_count += 1;
    }
    if !state.delete_provider_catalog_endpoint(&endpoint_id).await? {
        return Ok(Some(
            (
                http::StatusCode::NOT_FOUND,
                Json(json!({ "detail": format!("Endpoint {endpoint_id} 不存在") })),
            )
                .into_response(),
        ));
    }

    Ok(Some(
        Json(json!({
            "message": format!("Endpoint {endpoint_id} 已删除"),
            "affected_keys_count": affected_keys_count,
        }))
        .into_response(),
    ))
}
