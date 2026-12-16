use super::primitives::sanitize_wallet_gateway_response;
use super::{redeem_wallet_code, wallet_normalize_optional_string_field};
use aether_contracts::{rfc3339_utc, rfc3339_utc_opt};
use aether_public_auth::auth_session::{
    build_auth_wallet_summary_payload, resolve_authenticated_local_user,
};
use aether_public_auth::{build_auth_error_response, build_auth_json_response};
use axum::body::Body;
use axum::http::{self, Response};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::host::PublicWalletHost;
use crate::GatewayPublicRequestContext;

#[derive(Debug, Deserialize)]
struct WalletRedeemRequest {
    code: String,
}

fn wallet_build_redeem_order_no(now: chrono::DateTime<chrono::Utc>) -> String {
    format!(
        "po_{}_{}",
        now.format("%Y%m%d%H%M%S%6f"),
        &Uuid::new_v4().simple().to_string()[..12]
    )
}

fn build_wallet_payment_order_payload(
    record: &aether_data_contracts::repository::wallet::StoredAdminPaymentOrder,
) -> serde_json::Value {
    json!({
        "id": record.id,
        "order_no": record.order_no,
        "wallet_id": record.wallet_id,
        "user_id": record.user_id,
        "amount_usd": record.amount_usd,
        "pay_amount": record.pay_amount,
        "pay_currency": record.pay_currency,
        "exchange_rate": record.exchange_rate,
        "refunded_amount_usd": record.refunded_amount_usd,
        "refundable_amount_usd": record.refundable_amount_usd,
        "payment_method": record.payment_method,
        "gateway_order_id": record.gateway_order_id,
        "gateway_response": sanitize_wallet_gateway_response(record.gateway_response.clone()),
        "status": record.status,
        "created_at": rfc3339_utc(record.created_at),
        "paid_at": rfc3339_utc_opt(record.paid_at),
        "credited_at": rfc3339_utc_opt(record.credited_at),
        "expires_at": rfc3339_utc_opt(record.expires_at),
    })
}

pub(super) async fn handle_wallet_redeem<H>(
    state: &H,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
    request_body: Option<&axum::body::Bytes>,
) -> Response<Body>
where
    H: PublicWalletHost,
{
    let auth = match resolve_authenticated_local_user(state, request_context, headers).await {
        Ok(value) => value,
        Err(response) => return response.into(),
    };
    let Some(request_body) = request_body else {
        return build_auth_error_response(http::StatusCode::BAD_REQUEST, "缺少请求体", false);
    };
    let payload = match serde_json::from_slice::<WalletRedeemRequest>(request_body) {
        Ok(value) => value,
        Err(_) => {
            return build_auth_error_response(http::StatusCode::BAD_REQUEST, "输入验证失败", false)
        }
    };
    let code = match wallet_normalize_optional_string_field(Some(payload.code), 128) {
        Ok(Some(value)) => value,
        _ => {
            return build_auth_error_response(http::StatusCode::BAD_REQUEST, "输入验证失败", false)
        }
    };

    let outcome = match redeem_wallet_code(
        state,
        aether_data_contracts::repository::wallet::RedeemWalletCodeInput {
            code,
            user_id: auth.user.id.clone(),
            order_no: wallet_build_redeem_order_no(Utc::now()),
        },
    )
    .await
    {
        Ok(Some(value)) => value,
        Ok(None) => {
            return build_auth_error_response(
                http::StatusCode::SERVICE_UNAVAILABLE,
                "钱包兑换后端暂不可用",
                false,
            );
        }
        Err(err) => {
            return build_auth_error_response(
                http::StatusCode::INTERNAL_SERVER_ERROR,
                format!("wallet redeem failed: {err:?}"),
                false,
            );
        }
    };

    match outcome {
        aether_data_contracts::repository::wallet::RedeemWalletCodeOutcome::Redeemed {
            wallet,
            order,
            amount_usd,
            batch_name,
        } => build_auth_json_response(
            http::StatusCode::OK,
            json!({
                "order": build_wallet_payment_order_payload(&order),
                "wallet": build_auth_wallet_summary_payload(Some(&wallet)),
                "amount_usd": amount_usd,
                "batch_name": batch_name,
            }),
            None,
        ),
        aether_data_contracts::repository::wallet::RedeemWalletCodeOutcome::InvalidCode => {
            build_auth_error_response(http::StatusCode::BAD_REQUEST, "兑换码格式无效", false)
        }
        aether_data_contracts::repository::wallet::RedeemWalletCodeOutcome::CodeNotFound => {
            build_auth_error_response(http::StatusCode::NOT_FOUND, "兑换码不存在", false)
        }
        aether_data_contracts::repository::wallet::RedeemWalletCodeOutcome::CodeDisabled
        | aether_data_contracts::repository::wallet::RedeemWalletCodeOutcome::BatchDisabled => {
            build_auth_error_response(http::StatusCode::BAD_REQUEST, "兑换码已停用", false)
        }
        aether_data_contracts::repository::wallet::RedeemWalletCodeOutcome::CodeExpired => {
            build_auth_error_response(http::StatusCode::BAD_REQUEST, "兑换码已过期", false)
        }
        aether_data_contracts::repository::wallet::RedeemWalletCodeOutcome::CodeRedeemed => {
            build_auth_error_response(http::StatusCode::BAD_REQUEST, "兑换码已被使用", false)
        }
        aether_data_contracts::repository::wallet::RedeemWalletCodeOutcome::WalletInactive => {
            build_auth_error_response(http::StatusCode::BAD_REQUEST, "wallet is not active", false)
        }
    }
}
