//! Wallet family primitives shared by `reads` / `recharge` / `refunds` / `flow` /
//! `redeem` and by the sibling [`crate::payment`] family. They live in a leaf module
//! so the wallet family depends on one node that depends on nothing inside it.
//!
//! Three are compositions the app's `AppState` wrappers performed:
//! [`has_database_wallet_data_writer`], the gate in front of every in-process
//! scaffold, and [`process_payment_callback`] / [`redeem_wallet_code`], which drop
//! the auth-context cache when the repository reports `Applied` / `Redeemed`.

use aether_domain_billing::host::data_layer_error;
use aether_domain_users::UsersHost;
use aether_contracts::ContractError;
use aether_data_contracts::repository::wallet::{
    ProcessPaymentCallbackInput, ProcessPaymentCallbackOutcome, RedeemWalletCodeInput,
    RedeemWalletCodeOutcome, WalletLookupKey,
};
use aether_gateway_handler_support::request_utils::query_param_value;
use aether_public_auth::auth_session::{
    resolve_authenticated_local_user, AuthenticatedLocalUserContext,
};
use aether_public_auth::build_auth_error_response;
use axum::{body::Body, http, response::Response};
use chrono_tz::Tz;

use crate::host::PublicWalletHost;
use crate::GatewayPublicRequestContext;

/// Whether this process can write wallet rows to a real database.
/// `has_wallet_writer()` and `has_backends()` must agree: a writer without a reachable
/// backend is the test scaffolding case, not a working store.
pub(crate) fn has_database_wallet_data_writer<H>(state: &H) -> bool
where
    H: PublicWalletHost,
{
    state.data().has_wallet_writer() && state.data().has_backends()
}

/// Record one provider settlement and drop the auth-context cache when it moved a
/// balance.
/// The write is the data layer's; the drop is what makes the credited balance visible
/// to a live session.
pub(crate) async fn process_payment_callback<H>(
    state: &H,
    input: ProcessPaymentCallbackInput,
) -> Result<Option<ProcessPaymentCallbackOutcome>, ContractError>
where
    H: PublicWalletHost,
{
    let outcome = state
        .data()
        .process_payment_callback(input)
        .await
        .map_err(data_layer_error)?;
    if matches!(outcome, Some(ProcessPaymentCallbackOutcome::Applied { .. })) {
        UsersHost::invalidate_auth_context_cache(state);
    }
    Ok(outcome)
}

/// Redeem one code and drop the auth-context cache when it credited a wallet.
///
/// Same shape and same reason as [`process_payment_callback`].
pub(crate) async fn redeem_wallet_code<H>(
    state: &H,
    input: RedeemWalletCodeInput,
) -> Result<Option<RedeemWalletCodeOutcome>, ContractError>
where
    H: PublicWalletHost,
{
    let outcome = state
        .data()
        .redeem_wallet_code(input)
        .await
        .map_err(data_layer_error)?;
    if matches!(outcome, Some(RedeemWalletCodeOutcome::Redeemed { .. })) {
        UsersHost::invalidate_auth_context_cache(state);
    }
    Ok(outcome)
}

/// Auth context, paging window and wallet snapshot shared by every wallet
/// handler before it renders its own payload.
pub(crate) struct WalletRequestScope {
    pub(super) auth: AuthenticatedLocalUserContext,
    pub(super) wallet: Option<aether_data_contracts::repository::wallet::StoredWalletSnapshot>,
    pub(super) limit: usize,
    pub(super) offset: usize,
}

pub(crate) async fn resolve_wallet_request_scope<H>(
    state: &H,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
) -> Result<WalletRequestScope, crate::ApiError>
where
    H: PublicWalletHost,
{
    let auth = resolve_authenticated_local_user(state, request_context, headers).await?;
    let query = request_context.request_query_string.as_deref();
    let limit = parse_wallet_limit(query).map_err(|detail| {
        build_auth_error_response(http::StatusCode::BAD_REQUEST, detail, false)
    })?;
    let offset = parse_wallet_offset(query).map_err(|detail| {
        build_auth_error_response(http::StatusCode::BAD_REQUEST, detail, false)
    })?;
    // `find_wallet` is declared by both `UsersHost` and `BillingHost`; both are
    // the same `AppState::find_wallet`, and the qualified form is what keeps the
    // call unambiguous.
    let wallet = aether_domain_billing::BillingHost::find_wallet(
        state,
        WalletLookupKey::UserId(&auth.user.id),
    )
    .await
    .map_err(|err| {
        build_auth_error_response(
            http::StatusCode::INTERNAL_SERVER_ERROR,
            format!("wallet lookup failed: {err:?}"),
            false,
        )
    })?;
    Ok(WalletRequestScope {
        auth,
        wallet,
        limit,
        offset,
    })
}

fn parse_wallet_limit(query: Option<&str>) -> Result<usize, String> {
    match query_param_value(query, "limit") {
        Some(value) => {
            let parsed = value
                .parse::<usize>()
                .map_err(|_| "limit must be an integer between 1 and 200".to_string())?;
            if (1..=200).contains(&parsed) {
                Ok(parsed)
            } else {
                Err("limit must be an integer between 1 and 200".to_string())
            }
        }
        None => Ok(50),
    }
}

fn parse_wallet_offset(query: Option<&str>) -> Result<usize, String> {
    match query_param_value(query, "offset") {
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| "offset must be a non-negative integer".to_string()),
        None => Ok(0),
    }
}

pub(crate) fn wallet_timezone<H>(state: &H) -> Tz
where
    H: PublicWalletHost,
{
    state.maintenance_timezone()
}
const WALLET_RECHARGE_STORAGE_UNAVAILABLE_DETAIL: &str = "钱包充值后端暂不可用";
const WALLET_REFUND_STORAGE_UNAVAILABLE_DETAIL: &str = "钱包退款后端暂不可用";
pub(crate) const WALLET_SAFE_GATEWAY_RESPONSE_KEYS: &[&str] = &[
    "gateway",
    "display_name",
    "gateway_order_id",
    "payment_url",
    "payment_params",
    "submit_method",
    "qr_code",
    "expires_at",
    "pay_amount",
    "base_pay_amount",
    "fee_rate",
    "fee_amount",
    "pay_currency",
    "payment_channel",
    "code_url",
    "h5_url",
    "jsapi",
    "publishable_key",
    "intent_id",
    "payment_method_types",
    "provider_label",
    "subject",
    "instructions",
    "callback_url",
    "return_url",
    "integration_status",
    "manual_credit",
];

pub(crate) fn wallet_normalize_optional_string_field(
    value: Option<String>,
    max_chars: usize,
) -> Result<Option<String>, &'static str> {
    let Some(value) = value else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_chars {
        return Err("输入验证失败");
    }
    Ok(Some(trimmed.to_string()))
}

pub(crate) fn build_wallet_recharge_storage_unavailable_response() -> Response<Body> {
    build_auth_error_response(
        http::StatusCode::SERVICE_UNAVAILABLE,
        WALLET_RECHARGE_STORAGE_UNAVAILABLE_DETAIL,
        false,
    )
}

pub(crate) fn build_wallet_refund_storage_unavailable_response() -> Response<Body> {
    build_auth_error_response(
        http::StatusCode::SERVICE_UNAVAILABLE,
        WALLET_REFUND_STORAGE_UNAVAILABLE_DETAIL,
        false,
    )
}
