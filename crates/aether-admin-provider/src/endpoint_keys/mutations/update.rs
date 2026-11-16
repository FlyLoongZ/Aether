//! `PUT /api/admin/endpoints/keys/{id}` — patch one key.
//!
//! A key's credential identity can change in one edit, so the write is fenced:
//! `build_admin_update_provider_key_record` refuses a raw API key another key holds;
//! `build_provider_catalog_key_admin_cas_update` fences on the credential the operator
//! was looking at, so the loser of a concurrent edit gets `409 已刷新后重试`;
//! `learned_rpm_limit` has its own CAS so the patch cannot reset adaptive state.
//!
//! A changed model filter or `auto_fetch_models` re-fetches the list synchronously; a
//! fetch that yields nothing is a `500` naming the upstream's own error, because the
//! console expects a saved key to have its models. Pool scores are re-seeded and a
//! failure there is only logged; the response is the same key payload the list renders.

use crate::endpoint_keys::pool_scores::ensure_key_pool_scores_for_keys;
use crate::endpoint_keys::responses::{
    bad_request_response, conflict_response, not_found_response,
};
use crate::host::ProviderHost;
use crate::pool::config::admin_provider_pool_config;
use crate::shared::key_write::build_provider_catalog_key_admin_cas_update;
use crate::shared::paths::admin_update_key_id;
use crate::shared::payloads::AdminProviderKeyUpdatePatch;
use crate::write::keys::{
    admin_provider_key_update_requires_immediate_model_fetch,
    build_admin_update_provider_key_record,
};
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use aether_gateway_handler_support::catalog::build_admin_provider_key_response;
use aether_gateway_handler_support::provider_key_auth::provider_key_effective_api_formats;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) async fn maybe_handle<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };
    if decision.route_family.as_deref() != Some("endpoints_manage")
        || decision.route_kind.as_deref() != Some("update_key")
        || request_context.method() != http::Method::PUT
        || !request_context
            .path()
            .starts_with("/api/admin/endpoints/keys/")
    {
        return Ok(None);
    }

    let Some(key_id) = admin_update_key_id(request_context.path()) else {
        return Ok(Some(not_found_response("Key 不存在")));
    };
    let Some(request_body) = request_body else {
        return Ok(Some(bad_request_response("请求体不能为空")));
    };
    if !state.data().has_provider_catalog_reader() {
        return Ok(None);
    }

    let raw_value = match serde_json::from_slice::<serde_json::Value>(request_body) {
        Ok(value) => value,
        Err(_) => return Ok(Some(bad_request_response("请求体必须是合法的 JSON 对象"))),
    };
    let Some(raw_payload) = raw_value.as_object().cloned() else {
        return Ok(Some(bad_request_response("请求体必须是合法的 JSON 对象")));
    };
    let patch = match AdminProviderKeyUpdatePatch::from_object(raw_payload) {
        Ok(patch) => patch,
        Err(_) => return Ok(Some(bad_request_response("请求体必须是合法的 JSON 对象"))),
    };

    let Some(existing_key) = state
        .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Some(not_found_response(format!("Key {key_id} 不存在"))));
    };
    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&existing_key.provider_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Some(not_found_response(format!(
            "Provider {} 不存在",
            existing_key.provider_id
        ))));
    };

    let updated_record = match build_admin_update_provider_key_record(
        state,
        &provider,
        &existing_key,
        patch,
    )
    .await
    {
        Ok(record) => record,
        Err(detail) => return Ok(Some(bad_request_response(detail))),
    };
    let admin_update = build_provider_catalog_key_admin_cas_update(
        &existing_key,
        updated_record.clone(),
        &provider.provider_type,
    );
    if !state
        .compare_and_update_provider_catalog_key_admin_state(&admin_update)
        .await?
    {
        return Ok(Some(conflict_response(
            "Key 凭据或配置已被其他请求更新，请刷新后重试",
        )));
    }
    let Some(mut updated) = state
        .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(None);
    };
    if updated_record.learned_rpm_limit != existing_key.learned_rpm_limit {
        let Some(reloaded) = state
            .set_provider_catalog_key_learned_rpm_limit(
                &key_id,
                updated_record.learned_rpm_limit,
                updated_record.updated_at,
            )
            .await?
        else {
            return Ok(None);
        };
        updated = reloaded;
    }
    let should_overwrite_allowed_models_immediately =
        admin_provider_key_update_requires_immediate_model_fetch(&existing_key, &updated);
    let updated = if should_overwrite_allowed_models_immediately {
        let summary = state
            .perform_model_fetch_for_key(&provider.id, &updated.id)
            .await?;
        if summary.succeeded == 0 {
            let detail = state
                .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
                .await?
                .into_iter()
                .next()
                .and_then(|key| key.last_models_fetch_error)
                .unwrap_or_else(|| "未获取到可用上游模型".to_string());
            return Err(ContractError::Internal(format!(
                "开启自动获取模型后同步上游模型失败: {detail}"
            )));
        }

        state
            .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id))
            .await?
            .into_iter()
            .next()
            .unwrap_or(updated)
    } else {
        updated
    };
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
        .await?;
    if let Some(pool_config) = admin_provider_pool_config(&provider) {
        let score_ensure_budget = (pool_config.score_fallback_scan_limit as usize).clamp(1, 50_000);
        if let Err(err) = ensure_key_pool_scores_for_keys(
            state,
            &provider,
            &pool_config,
            std::slice::from_ref(&updated),
            now_unix_secs,
            score_ensure_budget,
        )
        .await
        {
            tracing::debug!(
                provider_id = %provider.id,
                key_id = %updated.id,
                error = ?err,
                "gateway admin provider key update: failed to seed pool score rows"
            );
        }
    }
    let api_formats =
        provider_key_effective_api_formats(&updated, &provider.provider_type, &endpoints);

    Ok(Some(
        Json(build_admin_provider_key_response(
            state.provider_ops_secret_key_ring(),
            crate::query::models::safe_model_fetch_error,
            &updated,
            &provider.provider_type,
            &api_formats,
            now_unix_secs,
        ))
        .into_response(),
    ))
}
