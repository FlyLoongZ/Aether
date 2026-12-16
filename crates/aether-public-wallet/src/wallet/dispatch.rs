use axum::body::Body;
use axum::http;
use axum::response::Response;

use crate::host::PublicWalletHost;
use crate::GatewayPublicRequestContext;

use super::flow::handle_wallet_flow;
use super::reads::{handle_wallet_balance, handle_wallet_today_cost, handle_wallet_transactions};
use super::redeem::handle_wallet_redeem;

pub async fn maybe_build_local_wallet_response<H>(
    state: &H,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    _client_ip: std::net::IpAddr,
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

    if decision.route_kind.as_deref() == Some("redeem")
        && request_context.request_path == "/api/wallet/redeem"
    {
        return Some(handle_wallet_redeem(state, request_context, headers, request_body).await);
    }

    None
}
