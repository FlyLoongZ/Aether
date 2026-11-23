//! `POST .../connect` and `POST .../disconnect`.
//!
//! `connect` validates everything a real connection would need — the stored ops
//! config, a resolvable `base_url`, a non-empty credential set — and then answers
//! the fixed "Rust execution runtime only" `400`. It is kept because the console's
//! button is still wired to it, and because the validation is what the console
//! shows when the config is incomplete.
//!
//! `disconnect` is stateless: there is nothing to disconnect, so it answers a
//! fixed success.

use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

use super::super::config::{
    admin_provider_ops_config_object, admin_provider_ops_credential_snapshot,
    resolve_admin_provider_ops_base_url,
};
use super::super::support::{
    AdminProviderOpsConnectRequest, ADMIN_PROVIDER_OPS_CONNECT_RUST_ONLY_MESSAGE,
};
use super::parse_json_object_payload;
use crate::host::ProviderHost;
use crate::shared::support::build_admin_provider_bad_request_response;

pub(super) async fn handle_admin_provider_ops_connect<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError> {
    let payload = match parse_json_object_payload::<AdminProviderOpsConnectRequest>(request_body) {
        Ok(payload) => payload,
        Err(response) => return Ok(response),
    };
    let provider_ids = [provider_id.to_string()];
    let Some(existing_provider) = state
        .read_provider_catalog_providers_by_ids(&provider_ids)
        .await?
        .into_iter()
        .next()
    else {
        return Ok(build_admin_provider_bad_request_response("Provider 不存在"));
    };
    let credential_snapshot =
        admin_provider_ops_credential_snapshot(state, &existing_provider).await?;
    let existing_provider = credential_snapshot.provider;
    let Some(provider_ops_config) = admin_provider_ops_config_object(&existing_provider) else {
        return Ok(build_admin_provider_bad_request_response("未配置操作设置"));
    };
    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(&provider_ids)
        .await?;
    if resolve_admin_provider_ops_base_url(
        &existing_provider,
        &endpoints,
        Some(provider_ops_config),
    )
    .is_none()
    {
        return Ok(build_admin_provider_bad_request_response(
            "Provider 未配置 base_url",
        ));
    }

    let actual_credentials = payload
        .credentials
        .filter(|value| !value.is_empty())
        .unwrap_or(credential_snapshot.credentials);
    if actual_credentials.is_empty() {
        return Ok(build_admin_provider_bad_request_response("未提供凭据"));
    }

    Ok((
        http::StatusCode::BAD_REQUEST,
        Json(json!({ "detail": ADMIN_PROVIDER_OPS_CONNECT_RUST_ONLY_MESSAGE })),
    )
        .into_response())
}

pub(super) fn handle_admin_provider_ops_disconnect() -> Response<Body> {
    Json(json!({
        "success": true,
        "message": "已断开连接",
    }))
    .into_response()
}
