//! `provider_strategy_manage`: the billing/quota/strategy views.
//!
//! `list_strategies` on a `GET` to the strategies root needs nothing. `update_provider_billing` on
//! a `PUT` and `reset_provider_quota` on a `DELETE` need a catalogue reader and writer;
//! `get_provider_stats` on a `GET` needs a catalogue reader and a usage reader.
//!
//! The availability checks live here, not in the builders, because they decide between two
//! envelopes that belong to the dispatch: `503 data unavailable` when this process has no reader,
//! and `404 provider not found` when it can read and the row is not there.
//!
//! Anything else in this family answers `404 Provider strategy route not found`, not `405`: the
//! route table is not this process's to publish. The path parsers are `crate::shared::paths`'s.

use crate::host::ProviderHost;
use crate::shared::paths::{
    admin_provider_id_for_provider_strategy_billing, admin_provider_id_for_provider_strategy_quota,
    admin_provider_id_for_provider_strategy_stats, is_admin_provider_strategy_strategies_root,
};
use crate::strategy::builders::{
    build_provider_strategy_list_response, build_provider_strategy_reset_quota_response,
    build_provider_strategy_stats_response, build_provider_strategy_update_billing_response,
    AdminProviderStrategyBillingRequest,
};
use crate::strategy::responses::{
    admin_provider_strategy_data_unavailable_response,
    ADMIN_PROVIDER_STRATEGY_DATA_UNAVAILABLE_DETAIL,
    ADMIN_PROVIDER_STRATEGY_STATS_DATA_UNAVAILABLE_DETAIL,
};
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::handler_values::query_param_value;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

/// The `provider_strategy_manage` half of the family dispatch.
///
/// It always answers: a request in this family but none of the four kinds gets the `404` at the
/// bottom rather than `None`, because the family is the control plane's decision.
pub async fn maybe_build_local_admin_provider_strategy_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("provider_strategy_manage") {
        return Ok(None);
    }

    if decision.route_kind.as_deref() == Some("list_strategies")
        && request_context.method() == http::Method::GET
        && is_admin_provider_strategy_strategies_root(request_context.path())
    {
        return Ok(Some(build_provider_strategy_list_response()));
    }

    if decision.route_kind.as_deref() == Some("update_provider_billing")
        && request_context.method() == http::Method::PUT
    {
        if !state.data().has_provider_catalog_reader()
            || !state.data().has_provider_catalog_writer()
        {
            return Ok(Some(admin_provider_strategy_data_unavailable_response(
                ADMIN_PROVIDER_STRATEGY_DATA_UNAVAILABLE_DETAIL,
            )));
        }

        let Some(provider_id) =
            admin_provider_id_for_provider_strategy_billing(request_context.path())
        else {
            return Ok(Some(admin_provider_strategy_provider_not_found_response()));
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
        let payload =
            match serde_json::from_slice::<AdminProviderStrategyBillingRequest>(request_body) {
                Ok(payload) => payload,
                Err(_) => {
                    return Ok(Some(
                        (
                            http::StatusCode::BAD_REQUEST,
                            Json(json!({ "detail": "请求数据验证失败" })),
                        )
                            .into_response(),
                    ));
                }
            };

        return Ok(Some(
            build_provider_strategy_update_billing_response(state, provider_id, payload).await?,
        ));
    }

    if decision.route_kind.as_deref() == Some("get_provider_stats")
        && request_context.method() == http::Method::GET
    {
        if !state.data().has_provider_catalog_reader() || !state.data().has_usage_reader() {
            return Ok(Some(admin_provider_strategy_data_unavailable_response(
                ADMIN_PROVIDER_STRATEGY_STATS_DATA_UNAVAILABLE_DETAIL,
            )));
        }

        let Some(provider_id) =
            admin_provider_id_for_provider_strategy_stats(request_context.path())
        else {
            return Ok(Some(admin_provider_strategy_provider_not_found_response()));
        };

        // A missing, unparsable or zero `hours` is 24: the console's default
        // window, which is also the one the dashboard's own chart starts at.
        let hours = query_param_value(request_context.query_string(), "hours")
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(24);

        return Ok(Some(
            build_provider_strategy_stats_response(state, provider_id, hours).await?,
        ));
    }

    if decision.route_kind.as_deref() == Some("reset_provider_quota")
        && request_context.method() == http::Method::DELETE
    {
        if !state.data().has_provider_catalog_reader()
            || !state.data().has_provider_catalog_writer()
        {
            return Ok(Some(admin_provider_strategy_data_unavailable_response(
                ADMIN_PROVIDER_STRATEGY_DATA_UNAVAILABLE_DETAIL,
            )));
        }

        let Some(provider_id) =
            admin_provider_id_for_provider_strategy_quota(request_context.path())
        else {
            return Ok(Some(admin_provider_strategy_provider_not_found_response()));
        };

        return Ok(Some(
            build_provider_strategy_reset_quota_response(state, provider_id).await?,
        ));
    }

    Ok(Some(admin_provider_strategy_dispatcher_not_found_response()))
}

fn admin_provider_strategy_provider_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "Provider not found" })),
    )
        .into_response()
}

fn admin_provider_strategy_dispatcher_not_found_response() -> Response<Body> {
    (
        http::StatusCode::NOT_FOUND,
        Json(json!({ "detail": "Provider strategy route not found" })),
    )
        .into_response()
}
