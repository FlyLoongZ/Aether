//! `GET|POST /api/admin/endpoints/health/**` — nine route kinds.
//!
//! | route kind | path | answer |
//! | --- | --- | --- |
//! | `health_summary` | `/health/summary` | endpoint and key totals, unhealthy and circuit-open counts |
//! | `key_health` | `/health/key/{id}` | one key's health, optionally one format |
//! | `recover_key_health` | `POST /health/keys/{id}` | reset one key's health and circuit state |
//! | `recover_all_keys_health` | `POST /health/keys` | the same for every key with an open circuit |
//! | `health_api_formats` | `/health/api-formats` | the public api-format monitor |
//! | `health_models` | `/health/models` | the public model monitor |
//! | `health_providers` | `/health/providers` | the public provider monitor |
//! | `health_related` | `/health/related?dimension=&value=` | the public related-rows view |
//! | `health_status` | `/health/status` | the per-api-format status list (the `users/me` dashboard reads the same payload) |
//!
//! Every kind is gated on the data layers it needs. The three `has_*` checks are
//! `state.data().has_*()` — this family has none of the `cfg(test)`
//! short-circuits the observability family had to keep on its trait — and a
//! missing layer is the route's `503`, not an error: the console renders
//! "Admin endpoint health data unavailable" and the process keeps serving
//! requests.
//!
//! The query parsers are one shape: `?field=` → parse → clamp to the
//! documented range → default. The defaults and ranges are the console's
//! contract (`lookback_hours` 1..=72, `per_format_limit` 10..=200, …), so they
//! are spelled out per route rather than shared as a helper with a table.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::handler_values::query_param_value;
use aether_contracts::ContractError;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

use crate::{
    extractors::{admin_health_key_id, admin_recover_key_id},
    health_builders::{
        build_admin_endpoint_health_status_payload, build_admin_health_summary_payload,
        build_admin_key_health_payload, recover_admin_key_health, recover_all_admin_key_health,
    },
    host::EndpointHost,
    options::{
        ApiFormatHealthMonitorOptions, HealthMonitorRelationDimension, ModelHealthMonitorOptions,
    },
};

const ADMIN_ENDPOINT_HEALTH_DATA_UNAVAILABLE_DETAIL: &str =
    "Admin endpoint health data unavailable";

/// The `503` every route in this file answers when a data layer is missing.
fn build_admin_endpoint_health_data_unavailable_response() -> Response<Body> {
    (
        http::StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "detail": ADMIN_ENDPOINT_HEALTH_DATA_UNAVAILABLE_DETAIL })),
    )
        .into_response()
}

/// The `400` the two `?dimension=` / `?value=` refusals answer with.
fn build_admin_endpoint_health_bad_request_response(detail: &str) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": detail })),
    )
        .into_response()
}

/// The `404` a route answers when the key id in the path does not resolve.
fn build_admin_endpoint_health_key_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "Key 不存在" })),
    )
        .into_response()
}

pub(crate) async fn maybe_build_local_admin_endpoints_health_response<H: EndpointHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("health_summary")
        && request_context.path() == "/api/admin/endpoints/health/summary"
    {
        if !state.data().has_provider_catalog_reader() {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let Some(payload) = build_admin_health_summary_payload(state).await else {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("key_health")
        && request_context
            .request_path
            .starts_with("/api/admin/endpoints/health/key/")
    {
        if !state.data().has_provider_catalog_reader() {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let Some(key_id) = admin_health_key_id(request_context.path()) else {
            return Ok(Some(build_admin_endpoint_health_key_not_found_response()));
        };
        let api_format = query_param_value(request_context.query_string(), "api_format");
        return Ok(Some(
            match build_admin_key_health_payload(state, &key_id, api_format.as_deref()).await {
                Some(payload) => Json(payload).into_response(),
                None => (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": format!("Key {key_id} 不存在") })),
                )
                    .into_response(),
            },
        ));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("recover_key_health")
        && request_context
            .request_path
            .starts_with("/api/admin/endpoints/health/keys/")
    {
        // Both layers: the recovery reads the key back and writes the default
        // health payload over it.
        if !state.data().has_provider_catalog_reader()
            || !state.data().has_provider_catalog_writer()
        {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let Some(key_id) = admin_recover_key_id(request_context.path()) else {
            return Ok(Some(build_admin_endpoint_health_key_not_found_response()));
        };
        let api_format = query_param_value(request_context.query_string(), "api_format");
        return Ok(Some(
            match recover_admin_key_health(state, &key_id, api_format.as_deref()).await {
                Some(payload) => Json(payload).into_response(),
                None => (
                    http::StatusCode::NOT_FOUND,
                    Json(json!({ "detail": format!("Key {key_id} 不存在") })),
                )
                    .into_response(),
            },
        ));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("recover_all_keys_health")
        && request_context.path() == "/api/admin/endpoints/health/keys"
    {
        if !state.data().has_provider_catalog_reader()
            || !state.data().has_provider_catalog_writer()
        {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let Some(payload) = recover_all_admin_key_health(state).await else {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("health_api_formats")
        && request_context.path() == "/api/admin/endpoints/health/api-formats"
    {
        if !state.data().has_provider_catalog_reader()
            || !state.data().has_request_candidate_reader()
        {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let lookback_hours = query_param_value(request_context.query_string(), "lookback_hours")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| (1..=72).contains(value))
            .unwrap_or(6);
        let per_format_limit =
            query_param_value(request_context.query_string(), "per_format_limit")
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|value| (10..=200).contains(value))
                .unwrap_or(60);
        let Some(payload) = state
            .build_api_format_health_monitor_payload(
                lookback_hours,
                per_format_limit,
                ApiFormatHealthMonitorOptions {
                    include_api_path: false,
                    include_provider_count: true,
                    include_key_count: true,
                },
            )
            .await
        else {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("health_models")
        && request_context.path() == "/api/admin/endpoints/health/models"
    {
        if !state.data().has_usage_reader() {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let lookback_hours = query_param_value(request_context.query_string(), "lookback_hours")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| (1..=72).contains(value))
            .unwrap_or(6);
        let model_limit = query_param_value(request_context.query_string(), "model_limit")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (1..=50).contains(value))
            .unwrap_or(12);
        let per_model_limit = query_param_value(request_context.query_string(), "per_model_limit")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (10..=200).contains(value))
            .unwrap_or(60);
        let Some(payload) = state
            .build_model_health_monitor_payload(
                lookback_hours,
                model_limit,
                per_model_limit,
                ModelHealthMonitorOptions {
                    include_provider_count: true,
                },
            )
            .await
        else {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("health_providers")
        && request_context.path() == "/api/admin/endpoints/health/providers"
    {
        if !state.data().has_provider_catalog_reader() || !state.data().has_usage_reader() {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let lookback_hours = query_param_value(request_context.query_string(), "lookback_hours")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| (1..=72).contains(value))
            .unwrap_or(6);
        let provider_limit = query_param_value(request_context.query_string(), "provider_limit")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (1..=100).contains(value))
            .unwrap_or(50);
        let per_provider_model_limit =
            query_param_value(request_context.query_string(), "per_provider_model_limit")
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|value| (1..=50).contains(value))
                .unwrap_or(12);
        let per_model_event_limit =
            query_param_value(request_context.query_string(), "per_model_limit")
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|value| (10..=200).contains(value))
                .unwrap_or(100);
        let Some(payload) = state
            .build_provider_health_monitor_payload(
                lookback_hours,
                provider_limit,
                per_provider_model_limit,
                per_model_event_limit,
            )
            .await
        else {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("health_related")
        && request_context.path() == "/api/admin/endpoints/health/related"
    {
        if !state.data().has_usage_reader() {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let Some(dimension) = query_param_value(request_context.query_string(), "dimension")
            .and_then(|value| HealthMonitorRelationDimension::parse(&value))
        else {
            return Ok(Some(build_admin_endpoint_health_bad_request_response(
                "dimension 必须是 endpoint、model 或 provider",
            )));
        };
        let Some(value) = query_param_value(request_context.query_string(), "value")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
        else {
            return Ok(Some(build_admin_endpoint_health_bad_request_response(
                "value 不能为空",
            )));
        };
        let lookback_hours = query_param_value(request_context.query_string(), "lookback_hours")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| (1..=72).contains(value))
            .unwrap_or(6);
        let related_limit = query_param_value(request_context.query_string(), "related_limit")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (1..=50).contains(value))
            .unwrap_or(8);
        let per_item_limit = query_param_value(request_context.query_string(), "per_item_limit")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| (10..=200).contains(value))
            .unwrap_or(100);
        let Some(payload) = state
            .build_related_health_monitor_payload(
                lookback_hours,
                dimension,
                &value,
                related_limit,
                per_item_limit,
            )
            .await
        else {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    if decision.route_family.as_deref() == Some("endpoints_health")
        && decision.route_kind.as_deref() == Some("health_status")
        && request_context.path() == "/api/admin/endpoints/health/status"
    {
        if !state.data().has_provider_catalog_reader()
            || !state.data().has_request_candidate_reader()
        {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        }
        let lookback_hours = query_param_value(request_context.query_string(), "lookback_hours")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| (1..=72).contains(value))
            .unwrap_or(6);
        let Some(payload) = build_admin_endpoint_health_status_payload(state, lookback_hours).await
        else {
            return Ok(Some(build_admin_endpoint_health_data_unavailable_response()));
        };
        return Ok(Some(Json(payload).into_response()));
    }

    Ok(None)
}
