//! `POST /api/admin/endpoints/providers/{id}/keys` — add one key.
//!
//! The mirror of `super::update` minus the CAS (a fresh key cannot conflict) plus two
//! retries: with `auto_fetch_models` the key fetches its model list synchronously and
//! the row is re-read so the response carries what the fetch wrote; a fetch that
//! yields nothing is a `500` naming the upstream error, because the console treats a
//! saved key as ready.
//!
//! `has_provider_catalog_reader` answers `None` rather than `503`: a read-only
//! deployment has no key creation at all, so the route is not served and the request
//! falls through to the `404` such a deployment always gave. The other endpoint
//! routes do exist there and answer `503 data unavailable`.

use crate::endpoint_keys::pool_scores::ensure_key_pool_scores_for_keys;
use crate::endpoint_keys::responses::{bad_request_response, not_found_response};
use crate::host::ProviderHost;
use crate::pool::config::admin_provider_pool_config;
use crate::shared::paths::admin_provider_id_for_keys;
use crate::shared::payloads::AdminProviderKeyCreateRequest;
use crate::write::keys::build_admin_create_provider_key_record;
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
        || decision.route_kind.as_deref() != Some("create_provider_key")
        || request_context.method() != http::Method::POST
        || !request_context
            .path()
            .starts_with("/api/admin/endpoints/providers/")
        || !request_context.path().ends_with("/keys")
    {
        return Ok(None);
    }

    let Some(provider_id) = admin_provider_id_for_keys(request_context.path()) else {
        return Ok(Some(not_found_response("Provider 不存在")));
    };
    let Some(request_body) = request_body else {
        return Ok(Some(bad_request_response("请求体不能为空")));
    };
    if !state.data().has_provider_catalog_reader() {
        return Ok(None);
    }
    let payload = match serde_json::from_slice::<AdminProviderKeyCreateRequest>(request_body) {
        Ok(payload) => payload,
        Err(_) => return Ok(Some(bad_request_response("请求体必须是合法的 JSON 对象"))),
    };
    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok(Some(not_found_response(format!(
            "Provider {provider_id} 不存在"
        ))));
    };
    let record = match build_admin_create_provider_key_record(state, &provider, payload).await {
        Ok(record) => record,
        Err(detail) => return Ok(Some(bad_request_response(detail))),
    };
    let Some(created) = state.create_provider_catalog_key(&record).await? else {
        return Ok(None);
    };
    let key_id = created.id.clone();
    let created = if created.auto_fetch_models {
        let summary = state
            .perform_model_fetch_for_key(&provider.id, &created.id)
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
            .unwrap_or(created)
    } else {
        created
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
            std::slice::from_ref(&created),
            now_unix_secs,
            score_ensure_budget,
        )
        .await
        {
            tracing::debug!(
                provider_id = %provider.id,
                key_id = %created.id,
                error = ?err,
                "gateway admin provider key create: failed to seed pool score rows"
            );
        }
    }
    let api_formats =
        provider_key_effective_api_formats(&created, &provider.provider_type, &endpoints);

    Ok(Some(
        Json(build_admin_provider_key_response(
            state.provider_ops_secret_key_ring(),
            crate::query::models::safe_model_fetch_error,
            &created,
            &provider.provider_type,
            &api_formats,
            now_unix_secs,
        ))
        .into_response(),
    ))
}
