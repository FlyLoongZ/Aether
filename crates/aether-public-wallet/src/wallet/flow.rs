use super::reads::{
    build_wallet_daily_usage_payload_from_ledger, build_wallet_live_today_usage_payload_for_user,
    build_wallet_payload, build_wallet_zero_today_entry, wallet_transaction_payload_from_record,
};
use super::wallet_timezone;
use aether_public_auth::build_auth_json_response;
use axum::body::Body;
use axum::http::{self, Response};
use serde_json::json;

use crate::host::PublicWalletHost;
use crate::GatewayPublicRequestContext;

fn wallet_flow_sort_key<H>(
    state: &H,
    item_type: &str,
    payload: &serde_json::Value,
) -> (String, u8, String)
where
    H: PublicWalletHost,
{
    match item_type {
        "daily_usage" => {
            let data = payload.get("data").unwrap_or(payload);
            let date = data
                .get("date")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let sort_dt = data
                .get("last_finalized_at")
                .and_then(serde_json::Value::as_str)
                .or_else(|| {
                    data.get("aggregated_at")
                        .and_then(serde_json::Value::as_str)
                })
                .unwrap_or("");
            (date.to_string(), 1, sort_dt.to_string())
        }
        _ => {
            let data = payload.get("data").unwrap_or(payload);
            let created_at = data
                .get("created_at")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            let local_date = chrono::DateTime::parse_from_rfc3339(created_at)
                .ok()
                .map(|value| {
                    value
                        .with_timezone(&wallet_timezone(state))
                        .date_naive()
                        .to_string()
                })
                .unwrap_or_default();
            (local_date, 0, created_at.to_string())
        }
    }
}

pub(super) async fn handle_wallet_flow<H>(
    state: &H,
    request_context: &GatewayPublicRequestContext,
    headers: &http::HeaderMap,
) -> Response<Body>
where
    H: PublicWalletHost,
{
    let super::WalletRequestScope {
        auth,
        wallet,
        limit,
        offset,
    } = match super::resolve_wallet_request_scope(state, request_context, headers).await {
        Ok(scope) => scope,
        Err(response) => return response.into(),
    };
    let Some(wallet) = wallet else {
        let mut payload = json!({
            "today_entry": serde_json::Value::Null,
            "items": [],
            "total": 0,
            "limit": limit,
            "offset": offset,
        });
        if let Some(object) = payload.as_object_mut() {
            if let Some(wallet_payload) = build_wallet_payload(None).as_object() {
                object.extend(wallet_payload.clone());
            }
        }
        return build_auth_json_response(http::StatusCode::OK, payload, None);
    };

    let mut today_entry =
        match build_wallet_live_today_usage_payload_for_user(state, &auth.user.id).await {
            Ok(Some(today_usage)) => today_usage,
            _ => build_wallet_zero_today_entry(state),
        };
    if today_entry
        .get("total_requests")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_default()
        == 0
    {
        if let Ok(Some(today_usage)) = state
            .data()
            .find_wallet_today_usage(&wallet.id, wallet_timezone(state).name())
            .await
        {
            today_entry = build_wallet_daily_usage_payload_from_ledger(&today_usage, true);
        }
    }

    let fetch_size = offset.saturating_add(limit).min(5200);
    let (transactions, tx_total) = state
        .list_admin_wallet_transactions(&wallet.id, fetch_size, 0)
        .await
        .unwrap_or((Vec::new(), 0));
    let daily_page = state
        .data()
        .list_wallet_daily_usage_history(&wallet.id, wallet_timezone(state).name(), fetch_size)
        .await
        .unwrap_or_default();

    let mut merged = transactions
        .iter()
        .map(|record| json!({ "type": "transaction", "data": wallet_transaction_payload_from_record(record) }))
        .collect::<Vec<_>>();
    merged.extend(daily_page.items.iter().map(|entry| {
        json!({
            "type": "daily_usage",
            "data": build_wallet_daily_usage_payload_from_ledger(entry, false)
        })
    }));
    merged.sort_by(|left, right| {
        let left_type = left
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let right_type = right
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        wallet_flow_sort_key(state, right_type, right)
            .cmp(&wallet_flow_sort_key(state, left_type, left))
    });
    let items = merged
        .into_iter()
        .skip(offset)
        .take(limit)
        .collect::<Vec<_>>();
    let total = tx_total.saturating_add(daily_page.total);

    let mut payload = json!({
        "today_entry": today_entry,
        "items": items,
        "total": total,
        "limit": limit,
        "offset": offset,
    });
    if let Some(object) = payload.as_object_mut() {
        if let Some(wallet_payload) = build_wallet_payload(Some(&wallet)).as_object() {
            object.extend(wallet_payload.clone());
        }
    }
    build_auth_json_response(http::StatusCode::OK, payload, None)
}
