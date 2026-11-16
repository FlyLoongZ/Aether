//! The `/api/admin/models/catalog` and `/api/admin/models/external*` routes.
//!
//! Ported from `handlers/admin/model/catalog_routes.rs`. Six decision arms, one per
//! `(route_family, route_kind, method, path)` tuple the control plane can hand
//! here; everything else answers `Ok(None)` and the dispatcher moves on.
//!
//! Two shapes are worth reading twice:
//!
//! * the catalogue and the cached external payload answer `503` — with two
//!   different details — when the process has no data layer or no cache entry
//!   *and* the upstream fetch failed. The console distinguishes them by sentence,
//!   so they are two constants, not one;
//! * the config `PUT` returns a nested result: the outer error is a transport
//!   failure, the inner `Err((status, body))` is a validation refusal the route
//!   renders verbatim (404 unknown node, 409 node unavailable, 400 bad body).

use crate::external_cache::{
    apply_admin_external_models_config_update, build_admin_external_models_config_payload,
    clear_admin_external_models_cache, read_admin_external_models_cache,
};
use crate::global::build_admin_model_catalog_payload;
use crate::host::ModelHost;
use aether_admin_api::{AdminAppState, AdminRequestContext, AdminRouteResult};
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

const ADMIN_MODEL_CATALOG_DATA_UNAVAILABLE_DETAIL: &str = "Admin model catalog data unavailable";

fn build_admin_model_catalog_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_MODEL_CATALOG_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}

pub async fn maybe_build_local_admin_model_catalog_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> AdminRouteResult
where
    H: ModelHost,
{
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() == Some("model_catalog_manage")
        && decision.route_kind.as_deref() == Some("catalog")
        && request_context.method() == http::Method::GET
        && request_context.path() == "/api/admin/models/catalog"
    {
        if !state.data().has_global_model_reader() || !state.data().has_provider_catalog_reader() {
            return Ok(Some(build_admin_model_catalog_data_unavailable_response()));
        }
        let Some(payload) = build_admin_model_catalog_payload(state).await else {
            return Ok(Some(build_admin_model_catalog_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    if decision.route_family.as_deref() == Some("model_external_manage")
        && decision.route_kind.as_deref() == Some("external")
        && request_context.method() == http::Method::GET
        && request_context.path() == "/api/admin/models/external"
    {
        return Ok(Some(
            match read_admin_external_models_cache(state, request_context.trace_id()).await? {
                Some(payload) => Json(payload).into_response(),
                None => (
                    http::StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({
                        "detail": "External models catalog unavailable"
                    })),
                )
                    .into_response(),
            },
        ));
    }

    if decision.route_family.as_deref() == Some("model_external_manage")
        && decision.route_kind.as_deref() == Some("external_config_get")
        && request_context.method() == http::Method::GET
        && request_context.path() == "/api/admin/models/external/config"
    {
        return Ok(Some(
            Json(build_admin_external_models_config_payload(state).await?).into_response(),
        ));
    }

    if decision.route_family.as_deref() == Some("model_external_manage")
        && decision.route_kind.as_deref() == Some("external_config_set")
        && request_context.method() == http::Method::PUT
        && request_context.path() == "/api/admin/models/external/config"
    {
        let Some(request_body) = request_body else {
            return Ok(Some(
                (
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": "请求数据验证失败" })),
                )
                    .into_response(),
            ));
        };
        return Ok(Some(
            match apply_admin_external_models_config_update(state, request_body).await? {
                Ok(payload) => state.attach_admin_audit_response(
                    Json(payload).into_response(),
                    "admin_external_models_config_updated",
                    "update_external_models_config",
                    "external_models_catalog",
                    "global",
                ),
                Err((status, payload)) => (status, Json(payload)).into_response(),
            },
        ));
    }

    if decision.route_family.as_deref() == Some("model_external_manage")
        && decision.route_kind.as_deref() == Some("clear_external_cache")
        && request_context.method() == http::Method::DELETE
        && request_context.path() == "/api/admin/models/external/cache"
    {
        return Ok(Some(
            Json(clear_admin_external_models_cache(state).await?).into_response(),
        ));
    }

    Ok(None)
}
