//! `GET /api/admin/endpoints/{id}` — one endpoint.
//!
//! `admin_endpoint_id` refuses a path with a second `/` after the prefix, so
//! `/api/admin/endpoints/keys/abc` never reaches this route: it falls through to the
//! endpoint-key family. That is why there is no route-kind/path-crossover check
//! here beyond the kind itself.

use super::extractors::admin_endpoint_id;
use super::reads::build_admin_endpoint_payload;
use super::support::build_admin_endpoints_data_unavailable_response;
use crate::host::ProviderHost;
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
        || decision.route_kind.as_deref() != Some("get_endpoint")
        || !request_context.path().starts_with("/api/admin/endpoints/")
    {
        return Ok(None);
    }

    if !state.data().has_provider_catalog_reader() {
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

    Ok(Some(
        match build_admin_endpoint_payload(state, &endpoint_id).await {
            Some(payload) => Json(payload).into_response(),
            None => (
                http::StatusCode::NOT_FOUND,
                Json(json!({ "detail": format!("Endpoint {endpoint_id} 不存在") })),
            )
                .into_response(),
        },
    ))
}
