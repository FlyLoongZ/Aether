//! Wallet family primitives shared by `reads` / `flow` / `redeem`. They live in
//! a leaf module so the wallet family depends on one node that depends on
//! nothing inside it.
//!
//! [`redeem_wallet_code`] is the composition the app's `AppState` wrapper
//! performed: it drops the auth-context cache when the repository reports
//! `Redeemed`.

use aether_contracts::ContractError;
use aether_data_contracts::repository::wallet::{
    RedeemWalletCodeInput, RedeemWalletCodeOutcome, WalletLookupKey,
};
use aether_domain_billing::host::data_layer_error;
use aether_domain_users::UsersHost;
use aether_gateway_handler_support::request_utils::query_param_value;
use aether_public_auth::auth_session::{
    resolve_authenticated_local_user, AuthenticatedLocalUserContext,
};
use aether_public_auth::build_auth_error_response;
use axum::http;
use chrono_tz::Tz;
use serde_json::{json, Value};

use crate::host::PublicWalletHost;
use crate::GatewayPublicRequestContext;

/// Redeem one code and drop the auth-context cache when it credited a wallet.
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

/// Project the stored gateway metadata onto scalar public fields.
///
/// The payment gateways are gone; redeem-code orders keep whatever internal
/// metadata the repository stored. Anything secret or structured is dropped so
/// an admin write can never leak through this payload.
pub(crate) fn sanitize_wallet_gateway_response(value: Option<Value>) -> Value {
    let Some(value) = value else {
        return json!({});
    };
    let Some(object) = value.as_object() else {
        return json!({});
    };
    let mut sanitized = serde_json::Map::new();
    for (key, item) in object {
        if key == "client_secret" || key.contains("encrypted") {
            continue;
        }
        if item.is_object() || item.is_array() {
            continue;
        }
        sanitized.insert(key.clone(), item.clone());
    }
    Value::Object(sanitized)
}
