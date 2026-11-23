use super::super::shared::{
    admin_wallet_payout_proof_projection, build_admin_wallet_not_found_response,
    build_admin_wallets_bad_request_response, resolve_admin_wallet_owner_summary,
};
use crate::host::BillingHost;
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use aether_contracts::{rfc3339_utc, rfc3339_utc_opt};
use aether_data_contracts::repository::wallet::WalletLookupKey;
use axum::{
    body::Body,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(in super::super) async fn build_admin_wallet_linked_record_response<H: BillingHost>(
    state: &AdminAppState<'_, H>,
    context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let parts = context
        .path()
        .trim_end_matches('/')
        .split('/')
        .collect::<Vec<_>>();
    if parts.len() != 7 || parts[4].is_empty() || parts[6].is_empty() {
        return Ok(build_admin_wallets_bad_request_response("钱包记录 ID 无效"));
    }
    let Some(wallet) = state
        .find_wallet(WalletLookupKey::WalletId(parts[4]))
        .await?
    else {
        return Ok(build_admin_wallet_not_found_response());
    };
    let owner = resolve_admin_wallet_owner_summary(state, &wallet).await?;
    let not_found = || {
        (
            StatusCode::NOT_FOUND,
            Json(json!({"detail":"Wallet record not found"})),
        )
            .into_response()
    };
    if parts[5] == "refunds" {
        let Some(refund) = state.find_wallet_refund(&wallet.id, parts[6]).await? else {
            return Ok(not_found());
        };
        let mut payload = serde_json::to_value(&refund)
            .map_err(|err| ContractError::Internal(err.to_string()))?;
        let obj = payload
            .as_object_mut()
            .expect("wallet refund serializes as object");
        // The record serializes its instants as RFC 3339 with chrono's default
        // offset spelling, so drop them and re-render through the canonical
        // `Z` formatter like every other wallet payload.
        for key in ["created_at", "updated_at", "processed_at", "completed_at"] {
            obj.remove(key);
        }
        obj.insert("owner_type".into(), json!(owner.owner_type));
        obj.insert("owner_name".into(), json!(owner.owner_name));
        obj.insert("wallet_status".into(), json!(wallet.status));
        obj.insert(
            "payout_proof".into(),
            json!(admin_wallet_payout_proof_projection(
                refund.payout_proof.as_ref()
            )),
        );
        obj.insert("created_at".into(), json!(rfc3339_utc(refund.created_at)));
        obj.insert("updated_at".into(), json!(rfc3339_utc(refund.updated_at)));
        obj.insert(
            "processed_at".into(),
            json!(rfc3339_utc_opt(refund.processed_at)),
        );
        obj.insert(
            "completed_at".into(),
            json!(rfc3339_utc_opt(refund.completed_at)),
        );
        return Ok(Json(json!({"refund":payload})).into_response());
    }
    let Some(transaction) = state
        .find_admin_wallet_transaction(&wallet.id, parts[6])
        .await?
    else {
        return Ok(not_found());
    };
    let mut payload = serde_json::to_value(&transaction)
        .map_err(|err| ContractError::Internal(err.to_string()))?;
    let obj = payload
        .as_object_mut()
        .expect("wallet transaction serializes as object");
    obj.remove("created_at");
    obj.insert("owner_type".into(), json!(owner.owner_type));
    obj.insert("owner_name".into(), json!(owner.owner_name));
    obj.insert("wallet_status".into(), json!(wallet.status));
    obj.insert(
        "created_at".into(),
        json!(rfc3339_utc_opt(transaction.created_at)),
    );
    Ok(Json(json!({"transaction":payload})).into_response())
}
