//! The four global-model `GET`s: routing preview, list, detail, providers.
//!
//! Ported from `handlers/admin/model/global_models/routes/core/reads.rs`. Each
//! handler first asks whether the process has the data layer at all (`503`), then
//! whether the path names an id (`404`), and only then whether the id exists
//! (`404`, with the id in the detail). The three answers are distinct on purpose:
//! the console shows "unavailable" differently from "gone".

use super::shared::{global_model_missing_response, global_model_not_found_response};
use crate::global::{
    build_admin_global_model_payload, build_admin_global_model_providers_payload,
    build_admin_global_models_payload,
};
use crate::global_models::helpers::build_admin_global_models_data_unavailable_response;
use crate::host::ModelHost;
use crate::routing::build_admin_global_model_routing_payload;
use crate::shared::{
    admin_global_model_id_from_path, admin_global_model_providers_id,
    admin_global_model_routing_id, is_admin_global_models_root,
};
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::handler_values::{query_param_optional_bool, query_param_value};
use aether_contracts::ContractError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};

pub(super) async fn maybe_build_local_admin_global_models_read_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Option<Response<Body>>, ContractError>
where
    H: ModelHost,
{
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() == Some("global_models_manage")
        && decision.route_kind.as_deref() == Some("routing_preview")
        && request_context.method() == http::Method::GET
    {
        return Ok(Some(
            build_routing_preview_response(state, request_context).await?,
        ));
    }

    if decision.route_family.as_deref() == Some("global_models_manage")
        && decision.route_kind.as_deref() == Some("list_global_models")
        && is_admin_global_models_root(request_context.path())
    {
        return Ok(Some(
            build_list_global_models_response(state, request_context).await?,
        ));
    }

    if decision.route_family.as_deref() == Some("global_models_manage")
        && decision.route_kind.as_deref() == Some("get_global_model")
        && request_context.method() == http::Method::GET
    {
        return Ok(Some(
            build_get_global_model_response(state, request_context).await?,
        ));
    }

    if decision.route_family.as_deref() == Some("global_models_manage")
        && decision.route_kind.as_deref() == Some("global_model_providers")
        && request_context.method() == http::Method::GET
    {
        return Ok(Some(
            build_global_model_providers_response(state, request_context).await?,
        ));
    }

    Ok(None)
}

async fn build_routing_preview_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() || !state.data().has_provider_catalog_reader() {
        return Ok(build_admin_global_models_data_unavailable_response());
    }
    let Some(global_model_id) = admin_global_model_routing_id(request_context.path()) else {
        return Ok(global_model_missing_response());
    };
    Ok(
        match build_admin_global_model_routing_payload(state, &global_model_id).await {
            Some(payload) => Json::<serde_json::Value>(payload).into_response(),
            None => global_model_not_found_response(&global_model_id),
        },
    )
}

async fn build_list_global_models_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() {
        return Ok(build_admin_global_models_data_unavailable_response());
    }
    let skip = query_param_value(request_context.query_string(), "skip")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let limit = query_param_value(request_context.query_string(), "limit")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0 && *value <= 1000)
        .unwrap_or(100);
    let is_active = query_param_optional_bool(request_context.query_string(), "is_active");
    let search = query_param_value(request_context.query_string(), "search");
    let Some(payload): Option<serde_json::Value> =
        build_admin_global_models_payload(state.data(), skip, limit, is_active, search).await
    else {
        return Ok(build_admin_global_models_data_unavailable_response());
    };
    Ok(Json(payload).into_response())
}

async fn build_get_global_model_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() {
        return Ok(build_admin_global_models_data_unavailable_response());
    }
    let Some(global_model_id) = admin_global_model_id_from_path(request_context.path()) else {
        return Ok(global_model_missing_response());
    };
    Ok(
        match build_admin_global_model_payload(state.data(), &global_model_id).await {
            Some(payload) => Json::<serde_json::Value>(payload).into_response(),
            None => global_model_not_found_response(&global_model_id),
        },
    )
}

async fn build_global_model_providers_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() || !state.data().has_provider_catalog_reader() {
        return Ok(build_admin_global_models_data_unavailable_response());
    }
    let Some(global_model_id) = admin_global_model_providers_id(request_context.path()) else {
        return Ok(global_model_missing_response());
    };
    Ok(
        match build_admin_global_model_providers_payload(state, &global_model_id).await {
            Some(payload) => Json::<serde_json::Value>(payload).into_response(),
            None => global_model_not_found_response(&global_model_id),
        },
    )
}
