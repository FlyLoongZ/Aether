//! `/api/admin/adaptive/**`: the per-key adaptive RPM mode.
//!
//! This merges three files that only ever spoke to each other:
//! `handlers/admin/system/adaptive/{shared,routes}.rs` (path split + dispatch) and
//! the five `AppState` extensions in
//! `handlers/admin/request/system/adaptive.rs` that the routes called. The payload
//! shaping was already in `aether_admin_values::system`; what moved here is the catalog
//! read-modify-write around it.

use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_admin_values::system::{
    admin_adaptive_dispatcher_not_found_response, admin_adaptive_key_not_found_response,
    admin_adaptive_key_payload, build_admin_adaptive_reset_learning_payload,
    build_admin_adaptive_set_limit_payload, build_admin_adaptive_stats_payload,
    build_admin_adaptive_summary_payload, build_admin_adaptive_toggle_mode_payload,
};
use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveState, ProviderCatalogKeyAdaptiveStateUpdate,
    StoredProviderCatalogKey,
};
use aether_gateway_handler_support::request_utils::query_param_value;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;

use crate::host::SystemHost;
use crate::paths::admin_adaptive_key_id_from_path;
use crate::proxy_error::build_proxy_error_response;

const ADMIN_ADAPTIVE_DATA_UNAVAILABLE_DETAIL: &str = "Admin adaptive data unavailable";

async fn find_admin_adaptive_key<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
) -> Result<Option<StoredProviderCatalogKey>, ContractError> {
    Ok(state
        .read_provider_catalog_keys_by_ids(std::slice::from_ref(&key_id.to_string()))
        .await?
        .into_iter()
        .next())
}

async fn load_admin_adaptive_candidate_keys<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    provider_id: Option<&str>,
) -> Result<Vec<StoredProviderCatalogKey>, ContractError> {
    if let Some(provider_id) = provider_id.filter(|value| !value.trim().is_empty()) {
        return state
            .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(
                &provider_id.to_string(),
            ))
            .await;
    }

    let provider_ids = state
        .list_provider_catalog_providers(false)
        .await?
        .into_iter()
        .map(|provider| provider.id)
        .collect::<Vec<_>>();
    if provider_ids.is_empty() {
        return Ok(vec![]);
    }
    state
        .list_provider_catalog_keys_by_provider_ids(&provider_ids)
        .await
}

pub async fn build_admin_adaptive_keys_response<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    provider_id: Option<&str>,
) -> Result<Response<Body>, ContractError> {
    let payload = load_admin_adaptive_candidate_keys(state, provider_id)
        .await?
        .into_iter()
        .filter(|key| key.rpm_limit.is_none())
        .map(|key| admin_adaptive_key_payload(&key))
        .collect::<Vec<_>>();
    Ok(Json(payload).into_response())
}

pub async fn build_admin_adaptive_summary_response<H: SystemHost>(
    state: &AdminAppState<'_, H>,
) -> Result<Response<Body>, ContractError> {
    let keys = load_admin_adaptive_candidate_keys(state, None).await?;
    Ok(Json(build_admin_adaptive_summary_payload(&keys)).into_response())
}

pub async fn build_admin_adaptive_stats_response<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
) -> Result<Response<Body>, ContractError> {
    let Some(key) = find_admin_adaptive_key(state, key_id).await? else {
        return Ok(admin_adaptive_key_not_found_response(key_id));
    };
    Ok(Json(build_admin_adaptive_stats_payload(&key)).into_response())
}

pub async fn toggle_admin_adaptive_mode_response<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    request_body: &Bytes,
) -> Result<Response<Body>, ContractError> {
    #[derive(Debug, Deserialize)]
    struct AdminAdaptiveToggleModeRequest {
        enabled: bool,
        #[serde(default)]
        fixed_limit: Option<u32>,
    }

    let body = match serde_json::from_slice::<AdminAdaptiveToggleModeRequest>(request_body) {
        Ok(payload) => payload,
        Err(_) => {
            return Ok(build_proxy_error_response(
                http::StatusCode::BAD_REQUEST,
                "invalid_request",
                "请求数据验证失败",
                None,
            ));
        }
    };
    let Some(mut key) = find_admin_adaptive_key(state, key_id).await? else {
        return Ok(admin_adaptive_key_not_found_response(key_id));
    };
    let message = if body.enabled {
        key.rpm_limit = None;
        "已切换为自适应模式，系统将自动学习并调整 RPM 限制".to_string()
    } else {
        let Some(fixed_limit) = body.fixed_limit else {
            return Ok((
                http::StatusCode::BAD_REQUEST,
                Json(json!({
                    "detail": "禁用自适应模式时必须提供 fixed_limit 参数",
                })),
            )
                .into_response());
        };
        if !(1..=100).contains(&fixed_limit) {
            return Ok((
                http::StatusCode::BAD_REQUEST,
                Json(json!({
                    "detail": "fixed_limit 超出范围（1-100）",
                })),
            )
                .into_response());
        }
        key.rpm_limit = Some(fixed_limit);
        format!("已切换为固定限制模式，RPM 限制设为 {fixed_limit}")
    };
    let Some(updated) = state.update_provider_catalog_key(&key).await? else {
        return Ok(admin_adaptive_key_not_found_response(key_id));
    };
    Ok(Json(build_admin_adaptive_toggle_mode_payload(&updated, message)).into_response())
}

pub async fn set_admin_adaptive_limit_response<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    limit: u32,
) -> Result<Response<Body>, ContractError> {
    let Some(mut key) = find_admin_adaptive_key(state, key_id).await? else {
        return Ok(admin_adaptive_key_not_found_response(key_id));
    };
    let was_adaptive = key.rpm_limit.is_none();
    key.rpm_limit = Some(limit);
    let Some(updated) = state.update_provider_catalog_key(&key).await? else {
        return Ok(admin_adaptive_key_not_found_response(key_id));
    };
    Ok(Json(build_admin_adaptive_set_limit_payload(
        &updated,
        was_adaptive,
        limit,
    ))
    .into_response())
}

pub async fn reset_admin_adaptive_learning_response<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
) -> Result<Response<Body>, ContractError> {
    for _ in 0..4 {
        let Some(key) = find_admin_adaptive_key(state, key_id).await? else {
            return Ok(admin_adaptive_key_not_found_response(key_id));
        };
        let expected = ProviderCatalogKeyAdaptiveState::from(&key);
        let next = ProviderCatalogKeyAdaptiveState {
            learned_rpm_limit: None,
            concurrent_429_count: Some(0),
            rpm_429_count: Some(0),
            last_429_at: None,
            last_429_type: None,
            adjustment_history: None,
            utilization_samples: None,
            last_probe_increase_at: None,
            last_rpm_peak: None,
        };
        if state
            .compare_and_update_provider_catalog_key_adaptive_state(
                &ProviderCatalogKeyAdaptiveStateUpdate {
                    key_id: key.id.clone(),
                    expected_encrypted_auth_config: None,
                    expected,
                    next,
                    status_snapshot_patch: json!({
                        "observation_count": 0,
                        "header_observation_count": 0,
                        "latest_upstream_limit": null,
                        "learning_confidence": 0.0,
                        "enforcement_active": false,
                        "known_boundary": null
                    }),
                    updated_at: None,
                },
            )
            .await?
        {
            return Ok(Json(build_admin_adaptive_reset_learning_payload(&key.id)).into_response());
        }
    }
    Err(ContractError::Internal(format!(
        "provider key {key_id} adaptive state changed repeatedly while resetting learning"
    )))
}

// ---------------------------------------------------------------------------
// Route dispatch
// ---------------------------------------------------------------------------

pub async fn maybe_build_local_admin_adaptive_response<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError> {
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() != Some("adaptive_manage") {
        return Ok(None);
    }

    if !state.data().has_provider_catalog_reader() {
        return Ok(Some(build_proxy_error_response(
            http::StatusCode::SERVICE_UNAVAILABLE,
            "data_unavailable",
            ADMIN_ADAPTIVE_DATA_UNAVAILABLE_DETAIL,
            Some(json!({
                "error": ADMIN_ADAPTIVE_DATA_UNAVAILABLE_DETAIL,
            })),
        )));
    }

    if decision.route_kind.as_deref() == Some("list_keys")
        && request_context.method() == http::Method::GET
        && matches!(
            request_context.path(),
            "/api/admin/adaptive/keys" | "/api/admin/adaptive/keys/"
        )
    {
        let provider_id = query_param_value(request_context.query_string(), "provider_id");
        return Ok(Some(
            build_admin_adaptive_keys_response(state, provider_id.as_deref()).await?,
        ));
    }

    if decision.route_kind.as_deref() == Some("summary")
        && request_context.method() == http::Method::GET
        && matches!(
            request_context.path(),
            "/api/admin/adaptive/summary" | "/api/admin/adaptive/summary/"
        )
    {
        return Ok(Some(build_admin_adaptive_summary_response(state).await?));
    }

    let key_id = admin_adaptive_key_id_from_path(request_context.path());
    if key_id.is_none() {
        return Ok(Some(admin_adaptive_dispatcher_not_found_response()));
    }
    let key_id = key_id.expect("checked is_some above");

    if decision.route_kind.as_deref() == Some("get_stats")
        && request_context.method() == http::Method::GET
        && request_context.path().ends_with("/stats")
    {
        return Ok(Some(
            build_admin_adaptive_stats_response(state, &key_id).await?,
        ));
    }

    if !state.data().has_provider_catalog_writer() {
        return Ok(Some(build_proxy_error_response(
            http::StatusCode::SERVICE_UNAVAILABLE,
            "data_unavailable",
            ADMIN_ADAPTIVE_DATA_UNAVAILABLE_DETAIL,
            Some(json!({
                "error": ADMIN_ADAPTIVE_DATA_UNAVAILABLE_DETAIL,
            })),
        )));
    }

    if decision.route_kind.as_deref() == Some("toggle_mode")
        && request_context.method() == http::Method::PATCH
        && request_context.path().ends_with("/mode")
    {
        let Some(request_body) = request_body else {
            return Ok(Some(build_proxy_error_response(
                http::StatusCode::BAD_REQUEST,
                "invalid_request",
                "请求数据验证失败",
                None,
            )));
        };
        return Ok(Some(
            toggle_admin_adaptive_mode_response(state, &key_id, request_body).await?,
        ));
    }

    if decision.route_kind.as_deref() == Some("set_limit")
        && request_context.method() == http::Method::PATCH
        && request_context.path().ends_with("/limit")
    {
        let Some(limit_value) = query_param_value(request_context.query_string(), "limit") else {
            return Ok(Some(
                (
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": "缺少 limit 参数" })),
                )
                    .into_response(),
            ));
        };
        let Ok(limit) = limit_value.parse::<u32>() else {
            return Ok(Some(
                (
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": "limit 必须是数字" })),
                )
                    .into_response(),
            ));
        };
        if !(1..=100).contains(&limit) {
            return Ok(Some(
                (
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({ "detail": "limit 超出范围（1-100）" })),
                )
                    .into_response(),
            ));
        }

        return Ok(Some(
            set_admin_adaptive_limit_response(state, &key_id, limit).await?,
        ));
    }

    if decision.route_kind.as_deref() == Some("reset_learning")
        && request_context.method() == http::Method::DELETE
        && request_context.path().ends_with("/learning")
    {
        return Ok(Some(
            reset_admin_adaptive_learning_response(state, &key_id).await?,
        ));
    }

    Ok(Some(admin_adaptive_dispatcher_not_found_response()))
}
