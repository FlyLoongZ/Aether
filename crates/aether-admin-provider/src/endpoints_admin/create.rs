//! `POST /api/admin/endpoints/providers/{id}/endpoints` — add one endpoint.
//!
//! `build_admin_create_provider_endpoint_record` is the record builder, reached
//! through the host. It owns the three refusals this route renders as `400`: the
//! `provider_id` must match the path, a fixed-type provider's endpoints cannot be
//! added by hand, and `max_retries` must be `0..=999`. It also normalizes the base URL
//! and fills the default body rules for the format.
//!
//! The write is [`ProviderHost::create_provider_catalog_endpoint`]: a data write, the
//! routing-cache invalidation, and the stored envelope opened on the way back. An
//! `Ok(None)` there means no catalog writer and answers the same `503` as the guard.

use super::extractors::admin_provider_id_for_endpoints;
use super::payloads::AdminProviderEndpointCreateRequest;
use super::support::build_admin_endpoints_data_unavailable_response;
use crate::host::ProviderHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_admin_values::provider::endpoints::build_admin_provider_endpoint_response;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) async fn maybe_handle<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() != Some("endpoints_manage")
        || decision.route_kind.as_deref() != Some("create_endpoint")
        || request_context.method() != http::Method::POST
        || !request_context
            .path()
            .starts_with("/api/admin/endpoints/providers/")
        || !request_context.path().ends_with("/endpoints")
    {
        return Ok(None);
    }

    if !state.data().has_provider_catalog_reader() || !state.data().has_provider_catalog_writer() {
        return Ok(Some(build_admin_endpoints_data_unavailable_response()));
    }

    let Some(provider_id) = admin_provider_id_for_endpoints(request_context.path()) else {
        return Ok(Some(
            (
                http::StatusCode::NOT_FOUND,
                Json(json!({ "detail": "Provider 不存在" })),
            )
                .into_response(),
        ));
    };
    let Some(request_body) = request_body else {
        return Ok(Some(
            (
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": "请求体不能为空" })),
            )
                .into_response(),
        ));
    };
    let payload = match serde_json::from_slice::<AdminProviderEndpointCreateRequest>(request_body) {
        Ok(payload) => payload,
        Err(_) => {
            return Ok(Some(
                (
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": "请求体必须是合法的 JSON 对象" })),
                )
                    .into_response(),
            ));
        }
    };
    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Some(
            (
                http::StatusCode::NOT_FOUND,
                Json(json!({ "detail": format!("Provider {provider_id} 不存在") })),
            )
                .into_response(),
        ));
    };
    let record = match state
        .build_admin_create_provider_endpoint_record(&provider, payload)
        .await
    {
        Ok(record) => record,
        Err(detail) => {
            return Ok(Some(
                (
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": detail })),
                )
                    .into_response(),
            ));
        }
    };
    let Some(created) = state.create_provider_catalog_endpoint(&record).await? else {
        return Ok(Some(build_admin_endpoints_data_unavailable_response()));
    };
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);

    Ok(Some(
        Json(build_admin_provider_endpoint_response(
            &created,
            &provider.name,
            0,
            0,
            now_unix_secs,
        ))
        .into_response(),
    ))
}
