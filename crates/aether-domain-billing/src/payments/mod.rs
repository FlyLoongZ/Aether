use crate::host::BillingHost;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use axum::{body::Body, response::Response};

mod orders;
mod redeem_codes;
mod routes;
pub mod shared;

use self::shared::{
    admin_payment_operator_id, admin_payment_order_id_from_detail_path,
    build_admin_payment_order_not_found_response, build_admin_payment_order_payload,
    build_admin_payment_orders_page_response, build_admin_payments_backend_unavailable_response,
    build_admin_payments_bad_request_response, build_admin_payments_data_unavailable_response,
    parse_admin_payments_limit, parse_admin_payments_offset,
};

pub(crate) async fn maybe_build_local_admin_payments_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    routes::maybe_build_local_admin_payments_response(state, request_context, request_body).await
}
