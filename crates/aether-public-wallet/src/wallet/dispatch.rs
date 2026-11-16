use axum::body::Body;
use axum::http;
use axum::response::Response;

use crate::host::PublicWalletHost;
use crate::GatewayPublicRequestContext;

use super::flow::handle_wallet_flow;
use super::reads::{handle_wallet_balance, handle_wallet_today_cost, handle_wallet_transactions};
use super::recharge::{
    handle_wallet_create_recharge, handle_wallet_recharge_detail, handle_wallet_recharge_list,
    handle_wallet_recharge_options, wallet_recharge_detail_path_matches,
};
use super::redeem::handle_wallet_redeem;
use super::refunds::{
    handle_wallet_create_refund, handle_wallet_refund_detail,
    handle_wallet_refund_eligible_providers, handle_wallet_refunds_list,
    wallet_refund_detail_path_matches,
};

pub async fn maybe_build_local_wallet_response<H>(
    state: &H,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    client_ip: std::net::IpAddr,
    request_body: Option<&axum::body::Bytes>,
) -> Option<Response<Body>>
where
    H: PublicWalletHost,
{
    let decision = request_context.control_decision.as_ref()?;
    if decision.route_family.as_deref() != Some("wallet") {
        return None;
    }

    if decision.route_kind.as_deref() == Some("balance")
        && request_context.request_path == "/api/wallet/balance"
    {
        return Some(handle_wallet_balance(state, request_context, headers).await);
    }

    if decision.route_kind.as_deref() == Some("today_cost")
        && request_context.request_path == "/api/wallet/today-cost"
    {
        return Some(handle_wallet_today_cost(state, request_context, headers).await);
    }

    if decision.route_kind.as_deref() == Some("transactions")
        && request_context.request_path == "/api/wallet/transactions"
    {
        return Some(handle_wallet_transactions(state, request_context, headers).await);
    }

    if decision.route_kind.as_deref() == Some("flow")
        && request_context.request_path == "/api/wallet/flow"
    {
        return Some(handle_wallet_flow(state, request_context, headers).await);
    }

    if decision.route_kind.as_deref() == Some("list_refunds")
        && request_context.request_path == "/api/wallet/refunds"
    {
        return Some(handle_wallet_refunds_list(state, request_context, headers).await);
    }

    if decision.route_kind.as_deref() == Some("refund_eligible_providers")
        && request_context.request_path == "/api/wallet/refunds/eligible-providers"
    {
        return Some(
            handle_wallet_refund_eligible_providers(state, request_context, headers).await,
        );
    }

    if decision.route_kind.as_deref() == Some("refund_detail")
        && wallet_refund_detail_path_matches(&request_context.request_path)
    {
        return Some(handle_wallet_refund_detail(state, request_context, headers).await);
    }

    if decision.route_kind.as_deref() == Some("create_refund")
        && request_context.request_path == "/api/wallet/refunds"
    {
        return Some(
            handle_wallet_create_refund(state, request_context, headers, request_body).await,
        );
    }

    if decision.route_kind.as_deref() == Some("create_recharge_order")
        && request_context.request_path == "/api/wallet/recharge"
    {
        return Some(
            handle_wallet_create_recharge(state, request_context, headers, client_ip, request_body)
                .await,
        );
    }

    if decision.route_kind.as_deref() == Some("recharge_options")
        && request_context.request_path == "/api/wallet/recharge/options"
    {
        return Some(handle_wallet_recharge_options(state, request_context, headers).await);
    }

    if decision.route_kind.as_deref() == Some("redeem")
        && request_context.request_path == "/api/wallet/redeem"
    {
        return Some(handle_wallet_redeem(state, request_context, headers, request_body).await);
    }

    if decision.route_kind.as_deref() == Some("list_recharge_orders")
        && request_context.request_path == "/api/wallet/recharge"
    {
        return Some(handle_wallet_recharge_list(state, request_context, headers).await);
    }

    if decision.route_kind.as_deref() == Some("recharge_detail")
        && wallet_recharge_detail_path_matches(&request_context.request_path)
    {
        return Some(handle_wallet_recharge_detail(state, request_context, headers).await);
    }

    None
}
