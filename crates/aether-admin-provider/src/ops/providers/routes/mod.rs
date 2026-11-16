//! `/api/admin/provider-ops/providers/{provider_id}/...` — the route dispatch.
//!
//! One `route_kind` match. The order is load-bearing twice: `batch_balance` is
//! checked before any provider id is parsed (it names no provider), and the
//! provider id comes from whichever path parser matches, because a single
//! provider has a different sub-path per route kind.
//!
//! The catalogue-reader probe short-circuits every route except
//! `disconnect_provider`: disconnecting is stateless, so it answers on a host
//! with no provider catalogue at all.

mod actions;
mod batch;
mod config;
mod connect;
mod read;
mod verify;

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};

use crate::host::ProviderHost;
use crate::shared::paths::{
    admin_provider_id_for_provider_ops_balance, admin_provider_id_for_provider_ops_checkin,
    admin_provider_id_for_provider_ops_config, admin_provider_id_for_provider_ops_connect,
    admin_provider_id_for_provider_ops_disconnect, admin_provider_id_for_provider_ops_status,
    admin_provider_id_for_provider_ops_verify, admin_provider_ops_action_route_parts,
};

/// One `{"detail": …}` `400` body.
///
/// The Provider Ops routes answer bad request bodies with a detail string, not
/// with an error type: the console renders `detail` verbatim. Three of the six
/// route modules used to carry their own copy of this pair while the app's
/// `ApiError` carried the rendered response through `?`; with `ApiError` gone the
/// pair has one home and `Err(Response<Body>)` is the short-circuit.
pub(super) fn bad_request_detail_response(detail: &str) -> Response<Body> {
    (
        http::StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "detail": detail })),
    )
        .into_response()
}

/// Deserialize a JSON *object* body, or answer the `400` the console expects.
pub(super) fn parse_json_object_payload<T>(
    request_body: Option<&Bytes>,
) -> Result<T, Response<Body>>
where
    T: serde::de::DeserializeOwned,
{
    let Some(request_body) = request_body else {
        return Err(bad_request_detail_response("请求体不能为空"));
    };
    let raw_value = serde_json::from_slice::<serde_json::Value>(request_body)
        .map_err(|_| bad_request_detail_response("请求体必须是合法的 JSON 对象"))?;
    if !raw_value.is_object() {
        return Err(bad_request_detail_response("请求体必须是合法的 JSON 对象"));
    }
    serde_json::from_value::<T>(raw_value)
        .map_err(|_| bad_request_detail_response("请求体必须是合法的 JSON 对象"))
}

pub(crate) async fn maybe_build_local_admin_provider_ops_providers_response<
    H: ProviderHost + Sized + Clone + 'static,
>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("provider_ops_manage") {
        return Ok(None);
    }

    let route_kind = decision.route_kind.as_deref().unwrap_or_default();
    if !state.data().has_provider_catalog_reader() && route_kind != "disconnect_provider" {
        return Ok(None);
    }

    if route_kind == "batch_balance" {
        return batch::handle_admin_provider_ops_batch_balance(state, request_body)
            .await
            .map(Some);
    }

    let action_route = (route_kind == "execute_provider_action")
        .then(|| admin_provider_ops_action_route_parts(request_context.path()))
        .flatten();
    let Some(provider_id) =
        provider_id_for_route(request_context.path(), route_kind, action_route.as_ref())
    else {
        return Ok(None);
    };

    if decision.route_kind.as_deref() != Some(route_kind) {
        return Ok(None);
    }

    let response = match route_kind {
        "save_provider_config" => {
            let Some(response) =
                config::handle_admin_provider_ops_save_config(state, &provider_id, request_body)
                    .await?
            else {
                return Ok(None);
            };
            response
        }
        "verify_provider" => {
            verify::handle_admin_provider_ops_verify(state, &provider_id, request_body).await?
        }
        "connect_provider" => {
            connect::handle_admin_provider_ops_connect(state, &provider_id, request_body).await?
        }
        "get_provider_balance"
        | "refresh_provider_balance"
        | "provider_checkin"
        | "execute_provider_action" => {
            let Some(response) = actions::handle_admin_provider_ops_action(
                state,
                &provider_id,
                route_kind,
                action_route.as_ref(),
                request_context.query_string(),
                request_body,
            )
            .await?
            else {
                return Ok(None);
            };
            response
        }
        "delete_provider_config" => {
            let Some(response) =
                config::handle_admin_provider_ops_delete_config(state, &provider_id).await?
            else {
                return Ok(None);
            };
            response
        }
        "disconnect_provider" => connect::handle_admin_provider_ops_disconnect(),
        "get_provider_status" | "get_provider_config" => {
            read::handle_admin_provider_ops_read(state, &provider_id, route_kind).await?
        }
        _ => return Ok(None),
    };

    Ok(Some(response))
}

fn provider_id_for_route(
    request_path: &str,
    route_kind: &str,
    action_route: Option<&(String, String)>,
) -> Option<String> {
    if !matches!(
        route_kind,
        "get_provider_status"
            | "get_provider_config"
            | "save_provider_config"
            | "delete_provider_config"
            | "verify_provider"
            | "connect_provider"
            | "disconnect_provider"
            | "get_provider_balance"
            | "refresh_provider_balance"
            | "provider_checkin"
            | "execute_provider_action"
    ) {
        return None;
    }

    admin_provider_id_for_provider_ops_config(request_path)
        .or_else(|| admin_provider_id_for_provider_ops_status(request_path))
        .or_else(|| admin_provider_id_for_provider_ops_verify(request_path))
        .or_else(|| admin_provider_id_for_provider_ops_connect(request_path))
        .or_else(|| admin_provider_id_for_provider_ops_balance(request_path))
        .or_else(|| admin_provider_id_for_provider_ops_checkin(request_path))
        .or_else(|| action_route.map(|(provider_id, _)| provider_id.clone()))
        .or_else(|| admin_provider_id_for_provider_ops_disconnect(request_path))
}
