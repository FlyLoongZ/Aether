use super::{
    admin_payment_order_id_from_detail_path, build_admin_payment_order_not_found_response,
    build_admin_payment_order_payload, build_admin_payment_orders_page_response,
    build_admin_payments_backend_unavailable_response, build_admin_payments_bad_request_response,
    parse_admin_payments_limit, parse_admin_payments_offset,
};
use crate::host::BillingHost;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::handler_values::query_param_value;
use aether_contracts::ContractError;
use axum::{
    body::Body,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(super) async fn maybe_build_local_admin_payment_orders_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    _request_body: Option<&axum::body::Bytes>,
    route_kind: Option<&str>,
) -> Result<Option<Response<Body>>, ContractError> {
    match route_kind {
        Some("list_orders") => Ok(Some(
            build_admin_payment_list_orders_response(state, request_context).await?,
        )),
        Some("get_order") => Ok(Some(
            build_admin_payment_get_order_response(state, request_context).await?,
        )),
        _ => Ok(None),
    }
}

async fn build_admin_payment_list_orders_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let query = request_context.query_string();
    let limit = match parse_admin_payments_limit(query) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_payments_bad_request_response(detail)),
    };
    let offset = match parse_admin_payments_offset(query) {
        Ok(value) => value,
        Err(detail) => return Ok(build_admin_payments_bad_request_response(detail)),
    };
    let status = query_param_value(query, "status");
    let payment_method = query_param_value(query, "payment_method");

    let Some((items, total)) = state
        .list_admin_payment_orders(status.as_deref(), payment_method.as_deref(), limit, offset)
        .await?
    else {
        return Ok(build_admin_payment_orders_page_response(
            Vec::new(),
            0,
            limit,
            offset,
        ));
    };

    Ok(build_admin_payment_orders_page_response(
        items
            .iter()
            .map(build_admin_payment_order_payload)
            .collect::<Vec<_>>(),
        total,
        limit,
        offset,
    ))
}

async fn build_admin_payment_get_order_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some(order_id) = admin_payment_order_id_from_detail_path(request_context.path()) else {
        return Ok(build_admin_payment_order_not_found_response());
    };
    match state.read_admin_payment_order(&order_id).await? {
        crate::AdminWalletMutationOutcome::Applied(order) => Ok(Json(json!({
            "order": build_admin_payment_order_payload(&order),
        }))
        .into_response()),
        crate::AdminWalletMutationOutcome::NotFound => {
            Ok(build_admin_payment_order_not_found_response())
        }
        crate::AdminWalletMutationOutcome::Invalid(detail) => {
            Ok(build_admin_payments_bad_request_response(detail))
        }
        crate::AdminWalletMutationOutcome::Unavailable => {
            Ok(build_admin_payments_backend_unavailable_response(
                "Payment order read backend unavailable",
            ))
        }
    }
}
