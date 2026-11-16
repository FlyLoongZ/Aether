use super::super::super::build_admin_users_bad_request_response;
use super::super::helpers::attach_audit_response;
use super::super::paths::admin_user_api_key_full_key_parts;

use crate::host::{data_layer_error, UsersHost};
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use aether_gateway_handler_support::admin_proxy::mark_sensitive_admin_response_no_store;
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(crate) async fn build_admin_reveal_user_api_key_response<H: UsersHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some((user_id, key_id)) = admin_user_api_key_full_key_parts(request_context.path()) else {
        return Ok(build_admin_users_bad_request_response(
            "缺少 user_id 或 key_id",
        ));
    };

    let records = state
        .data()
        .list_auth_api_key_export_records_by_user_ids(std::slice::from_ref(&user_id))
        .await
        .map_err(data_layer_error)?;
    let Some(record) = records
        .into_iter()
        .find(|record| record.api_key_id == key_id)
    else {
        return Ok((
            http::StatusCode::NOT_FOUND,
            Json(json!({ "detail": "API Key不存在或不属于该用户" })),
        )
            .into_response());
    };

    let Some(ciphertext) = record.key_encrypted.as_deref().map(str::trim) else {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "该密钥没有存储完整密钥信息" })),
        )
            .into_response());
    };
    if ciphertext.is_empty() {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "该密钥没有存储完整密钥信息" })),
        )
            .into_response());
    }

    let full_key = match state.decrypt_or_migrate_auth_api_key_secret(&record).await {
        Ok(value) => value,
        Err(_) => {
            return Ok((
                http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "detail": "解密或校验密钥失败" })),
            )
                .into_response())
        }
    };

    Ok(mark_sensitive_admin_response_no_store(
        attach_audit_response(
            state,
            Json(json!({ "key": full_key })).into_response(),
            "admin_user_api_key_revealed",
            "reveal_user_api_key",
            "user_api_key",
            &key_id,
        ),
    ))
}
