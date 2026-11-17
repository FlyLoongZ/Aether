use super::super::super::build_admin_users_bad_request_response;
use super::super::helpers::attach_audit_response;
use super::super::paths::admin_user_api_key_refresh_parts;

use crate::host::{data_layer_error, UsersHost};
use aether_admin_api::AdminAppState;
use aether_admin_api::AdminRequestContext;
use aether_contracts::ContractError;
use aether_gateway_handler_support::admin_proxy::mark_sensitive_admin_response_no_store;
use aether_gateway_handler_support::api_keys::masked_gateway_api_key_display;
use aether_system_config::{open_auth_api_key_secret, seal_auth_api_key_secret};
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub(crate) async fn build_admin_refresh_user_api_key_response<H: UsersHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    if !state.data().has_auth_api_key_writer() {
        return Ok(crate::build_admin_users_read_only_response(
            "当前为只读模式，无法刷新用户 API Key",
        ));
    }

    let Some((user_id, api_key_id)) = admin_user_api_key_refresh_parts(request_context.path())
    else {
        return Ok(build_admin_users_bad_request_response(
            "缺少 user_id 或 key_id",
        ));
    };

    let records = state
        .data()
        .list_auth_api_key_export_records_by_user_ids(std::slice::from_ref(&user_id))
        .await
        .map_err(data_layer_error)?;
    let Some(existing) = records
        .into_iter()
        .find(|record| record.api_key_id == api_key_id)
    else {
        return Ok((
            http::StatusCode::NOT_FOUND,
            Json(json!({ "detail": "API Key不存在或不属于该用户" })),
        )
            .into_response());
    };

    let plaintext_key = crate::api_keys::generate_admin_user_api_key_plaintext();
    let next_key_hash = crate::api_keys::hash_admin_user_api_key(&plaintext_key);
    let Ok(next_key_encrypted) = seal_auth_api_key_secret(
        state.secret_key_ring(),
        &existing.user_id,
        &api_key_id,
        &next_key_hash,
        existing.is_standalone,
        &plaintext_key,
    ) else {
        return Ok(build_admin_users_bad_request_response("API密钥加密失败"));
    };

    let rotated = state
        .data()
        .rotate_auth_api_key_secret(
            aether_data_contracts::repository::auth::RotateAuthApiKeySecretRecord {
                api_key_id: api_key_id.clone(),
                user_id: None,
                expected_key_hash: existing.key_hash.clone(),
                next_key_hash,
                next_key_encrypted,
                scope: aether_data_contracts::repository::auth::ApiKeyRotationScope::Admin,
            },
        )
        .await
        .map_err(data_layer_error)?;
    let Some(rotated) = rotated else {
        return Ok((
            http::StatusCode::CONFLICT,
            Json(json!({ "detail": "该密钥刚被其他请求刷新，请重试" })),
        )
            .into_response());
    };
    state.invalidate_auth_context_cache();

    let display = open_auth_api_key_secret(state.secret_key_ring(), &rotated)
        .map(|projection| masked_gateway_api_key_display(Some(projection.plaintext.as_str())))
        .unwrap_or_else(|_| "****".to_string());
    Ok(mark_sensitive_admin_response_no_store(
        attach_audit_response(
            state,
            Json(json!({
                "id": rotated.api_key_id,
                "user_id": rotated.user_id,
                "name": rotated.name,
                "key": plaintext_key,
                "key_display": display,
                "message": "API密钥已刷新",
            }))
            .into_response(),
            "admin_user_api_key_refreshed",
            "refresh_user_api_key",
            "user_api_key",
            &api_key_id,
        ),
    ))
}
