//! The four pool batch bodies and the two automatic key cleanups.
//!
//! These are the bodies `pool_admin`'s batch routes call (`import`, `action`, `update`,
//! `cleanup-banned`) plus the two sweeps the quota probe runs after finding a key it cannot use.
//!
//! Nothing re-derives an envelope, since the seal/open pair is `crate::write::credentials` with
//! the process ring, and nothing re-derives a pool key, since the cooldown and cost resets are
//! `crate::pool::runtime` functions.
//!
//! Every exit path is a rendered answer (`404` for a provider id that is gone, `400` with the
//! validation detail, `503` for a missing catalogue writer, `200` with `{imported, skipped,`
//! `errors}`), so the bodies answer `Response<Body>` rather than `(StatusCode, Value)`.

use crate::host::ProviderHost;
use crate::pool::runtime::{clear_admin_provider_pool_cooldown, reset_admin_provider_pool_cost};
use crate::shared::payloads::{AdminProviderKeyBatchUpdateRequest, AdminProviderKeyUpdatePatch};
use crate::shared::support::AdminProviderPoolConfig;
use crate::write::credentials::{open_key_api_key, seal_key_api_key};
use crate::write::keys::{
    admin_provider_key_update_requires_immediate_model_fetch,
    build_admin_update_provider_key_record_with_existing_keys,
    parse_admin_provider_key_batch_update_patch,
};
use aether_admin_api::AdminAppState;
use aether_admin_observability::host::data_layer_error;
use aether_admin_values::provider::pool as admin_provider_pool_pure;
use aether_contracts::ContractError;
use aether_data_contracts::repository::pool_scores::{
    GetPoolMemberScoresByIdsQuery, ListPoolMemberScoresQuery, PoolMemberHardState,
    POOL_KIND_PROVIDER_KEY_POOL,
};
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyOAuthCredentialCasDelete, ProviderCatalogKeyOAuthCredentialFence,
    StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

/// Codex keys are deleted through a credential CAS, every other provider by id.
///
/// A Codex key carries an OAuth credential next to its API key, and the quota probe may be
/// replacing it while the sweep runs; deleting by id would remove the newer one.
fn provider_requires_credential_cas_cleanup(provider: &StoredProviderCatalogProvider) -> bool {
    provider.provider_type.trim().eq_ignore_ascii_case("codex")
}

/// The model-sync half of the batch reply, when the fetch did not run at all.
///
/// Deliberately detail-free: the fetch's own error text can carry an upstream URL or key
/// fragment, and the console only needs to know the models were not synchronised.
fn build_model_sync_failure_payload(requested: usize) -> Value {
    json!({
        "requested": requested,
        "attempted": 0,
        "succeeded": 0,
        "failed": requested,
        "skipped": 0,
        "error": "Model synchronization failed",
    })
}

/// `POST …/pool/batch-import` — insert many keys, reporting per-item failures.
///
/// A duplicate name, an absent API key, an unsupported format or a failed seal is reported in
/// `errors[]` and the batch proceeds; only "the catalogue has no writer" aborts.
pub async fn build_admin_pool_batch_import_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    payload: aether_admin_values::provider::pool::AdminPoolBatchImportRequest,
) -> Result<Response<Body>, ContractError> {
    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id.to_string()))
        .await?
        .into_iter()
        .next()
    else {
        return Ok((
            http::StatusCode::NOT_FOUND,
            Json(json!({ "detail": format!("Provider {provider_id} 不存在") })),
        )
            .into_response());
    };

    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
        .await?;
    let existing_keys = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
        .await?;
    let available_api_formats =
        admin_provider_pool_pure::admin_pool_resolved_api_formats(&endpoints, &existing_keys);
    if available_api_formats.is_empty() {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(
                json!({ "detail": "Provider 没有可用 endpoint 或现有 key，无法推断 api_formats" }),
            ),
        )
            .into_response());
    }

    let requested_api_formats = payload
        .api_formats
        .iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let available_api_format_set = available_api_formats
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    let api_formats = if requested_api_formats.is_empty() {
        available_api_formats.clone()
    } else {
        if let Some(unsupported) = requested_api_formats
            .iter()
            .find(|value| !available_api_format_set.contains(*value))
        {
            return Ok((
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": format!("Provider 不支持 api_format: {unsupported}") })),
            )
                .into_response());
        }
        requested_api_formats
    };

    let mut settings_map = match payload.settings {
        Some(Value::Object(map)) => map,
        Some(_) => {
            return Ok((
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": "settings payload must be an object" })),
            )
                .into_response());
        }
        None => Map::new(),
    };
    if let Some(proxy_node_id) = payload.proxy_node_id {
        settings_map
            .entry("proxy_node_id".to_string())
            .or_insert(Value::String(proxy_node_id));
    }
    let shared_settings = (!settings_map.is_empty()).then_some(Value::Object(settings_map));
    if let Some(settings) = shared_settings.as_ref() {
        if let Err(detail) =
            admin_provider_pool_pure::validate_admin_pool_key_settings_payload(settings)
        {
            return Ok((
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": detail })),
            )
                .into_response());
        }
    }

    let mut known_names = existing_keys
        .iter()
        .map(|key| key.name.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect::<BTreeSet<_>>();
    // Every stored key's plaintext, so a batch that repeats a key already in the
    // catalogue is reported instead of stored twice. A row that will not open is
    // skipped rather than failing the import: the seal is the reason a key exists,
    // and one damaged envelope must not block the other 200.
    let mut known_api_keys = existing_keys
        .iter()
        .filter_map(|key| {
            open_key_api_key(state.provider_ops_secret_key_ring(), key)
                .ok()
                .flatten()
        })
        .filter(|value| value != "__placeholder__")
        .collect::<BTreeSet<_>>();
    let mut imported = 0usize;
    let skipped = 0usize;
    let mut errors = Vec::new();
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);

    for (index, item) in payload.keys.iter().enumerate() {
        let api_key = item.api_key.trim();
        if api_key.is_empty() {
            errors.push(json!({
                "index": index,
                "reason": "api_key is empty",
            }));
            continue;
        }

        let name = item.name.trim();
        if name.is_empty() {
            errors.push(json!({
                "index": index,
                "reason": "name is empty",
            }));
            continue;
        }
        if known_names.contains(name) {
            errors.push(json!({
                "index": index,
                "reason": "该名称已存在于当前 Provider 或本次导入中",
            }));
            continue;
        }

        let auth_type = item.auth_type.trim().to_ascii_lowercase();
        let auth_type = if auth_type.is_empty() {
            "api_key".to_string()
        } else {
            auth_type
        };
        if !matches!(auth_type.as_str(), "api_key" | "bearer") {
            errors.push(json!({
                "index": index,
                "reason": "auth_type must be api_key or bearer",
            }));
            continue;
        }
        let requested_item_api_formats = item
            .api_formats
            .iter()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let item_api_formats = if requested_item_api_formats.is_empty() {
            api_formats.clone()
        } else {
            if let Some(unsupported) = requested_item_api_formats
                .iter()
                .find(|value| !available_api_format_set.contains(*value))
            {
                errors.push(json!({
                    "index": index,
                    "reason": format!("Provider 不支持 api_format: {unsupported}"),
                }));
                continue;
            }
            requested_item_api_formats
        };
        let item_settings = match admin_provider_pool_pure::resolve_admin_pool_key_settings(
            shared_settings.as_ref(),
            item.settings.as_ref(),
        ) {
            Ok(value) => value,
            Err(detail) => {
                errors.push(json!({
                    "index": index,
                    "reason": detail,
                }));
                continue;
            }
        };
        if known_api_keys.contains(api_key) {
            errors.push(json!({
                "index": index,
                "reason": "该 API Key 已存在于当前 Provider 或本次导入中",
            }));
            continue;
        }

        let key_id = uuid::Uuid::new_v4().to_string();
        let Ok(encrypted_api_key) = seal_key_api_key(
            state.provider_ops_secret_key_ring(),
            &provider.id,
            &key_id,
            api_key,
        ) else {
            errors.push(json!({
                "index": index,
                "reason": "gateway 未配置 provider key 加密密钥",
            }));
            continue;
        };
        let record = match admin_provider_pool_pure::build_admin_pool_batch_import_key_record(
            key_id,
            provider.id.clone(),
            name.to_string(),
            auth_type,
            item_api_formats,
            encrypted_api_key,
            None,
            item_settings.as_ref(),
            now_unix_secs,
        ) {
            Ok(value) => value,
            Err(err) => {
                errors.push(json!({
                    "index": index,
                    "reason": err.to_string(),
                }));
                continue;
            }
        };
        let Some(_) = state.create_provider_catalog_key(&record).await? else {
            return Ok((
                http::StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "detail": "Admin pool cleanup requires provider catalog writer" })),
            )
                .into_response());
        };
        known_names.insert(name.to_string());
        known_api_keys.insert(api_key.to_string());
        imported += 1;
    }

    Ok(Json(
        admin_provider_pool_pure::build_admin_pool_batch_import_result_payload(
            imported, skipped, errors,
        ),
    )
    .into_response())
}

/// `POST …/pool/cleanup-banned` — delete the keys a provider has banned.
///
/// The host's `build_admin_pool_cleanup_banned_keys_response` forwards here, and
/// `pool_admin::batch_routes::cleanup` still spells it as a host method.
pub async fn build_admin_pool_cleanup_banned_keys_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
) -> Result<Response<Body>, ContractError> {
    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id.to_string()))
        .await?
        .into_iter()
        .next()
    else {
        return Ok((
            http::StatusCode::NOT_FOUND,
            Json(json!({ "detail": format!("Provider {provider_id} 不存在") })),
        )
            .into_response());
    };

    let affected = cleanup_known_banned_provider_catalog_keys(state, &provider).await?;
    if affected == 0 {
        return Ok(Json(
            aether_admin_values::provider::pool::build_admin_pool_cleanup_empty_payload(
                "未发现可清理的异常账号",
            ),
        )
        .into_response());
    }

    Ok(
        Json(
            aether_admin_values::provider::pool::build_admin_pool_cleanup_result_payload(affected),
        )
        .into_response(),
    )
}

/// Delete every key the provider's catalogue marks as a known-banned account.
///
/// The quota probe calls it after a "banned" answer, which is why it takes a provider row rather
/// than an id: the probe already read it.
pub async fn cleanup_known_banned_provider_catalog_keys<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
) -> Result<usize, ContractError> {
    let banned_keys = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
        .await?
        .into_iter()
        .filter(admin_provider_pool_pure::admin_pool_key_is_known_banned)
        .collect::<Vec<_>>();
    delete_provider_catalog_keys_for_automatic_cleanup(state, provider, &banned_keys).await
}

/// Delete every key whose account quota the provider reports as exhausted.
///
/// Two sources, unioned: the key's stored status and the pool-score rows in `QuotaExhausted`
/// hard state, the second read only when the process has a score reader, paged at 10k.
pub async fn cleanup_quota_exhausted_provider_catalog_keys<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    provider_type: &str,
) -> Result<usize, ContractError> {
    let keys = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
        .await?;
    if keys.is_empty() {
        return Ok(0);
    }

    let known_key_ids = keys
        .iter()
        .map(|key| key.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut exhausted_key_ids = keys
        .iter()
        .filter(|key| {
            admin_provider_pool_pure::admin_pool_key_account_quota_exhausted(key, provider_type)
        })
        .map(|key| key.id.clone())
        .collect::<BTreeSet<_>>();

    if state.data().has_pool_score_reader() {
        let scope = crate::pure::provider_key_pool_score_scope();
        let page_size = 10_000usize;
        let mut offset = 0usize;
        loop {
            let scores = state
                .data()
                .list_pool_member_scores(&ListPoolMemberScoresQuery {
                    pool_kind: POOL_KIND_PROVIDER_KEY_POOL.to_string(),
                    pool_id: provider.id.clone(),
                    capability: Some(scope.capability.clone()),
                    scope_kind: Some(scope.scope_kind.clone()),
                    scope_id: scope.scope_id.clone(),
                    hard_states: vec![PoolMemberHardState::QuotaExhausted],
                    probe_statuses: None,
                    offset,
                    limit: page_size,
                })
                .await
                .map_err(data_layer_error)?;
            if scores.is_empty() {
                break;
            }
            let page_len = scores.len();
            for score in scores {
                if known_key_ids.contains(score.member_id.as_str()) {
                    exhausted_key_ids.insert(score.member_id);
                }
            }
            if page_len < page_size {
                break;
            }
            offset = offset.saturating_add(page_size);
        }
    }

    let exhausted_keys = keys
        .iter()
        .filter(|key| exhausted_key_ids.contains(&key.id))
        .cloned()
        .collect::<Vec<_>>();
    delete_provider_catalog_keys_for_automatic_cleanup(state, provider, &exhausted_keys).await
}

/// The shared tail of the two sweeps: delete, drop the key's pool state, prune refs.
///
/// The order matters: the cooldown and cost entries go before the refs are pruned, so a
/// scheduler reading in between sees a key that is already cooling down and costing nothing.
async fn delete_provider_catalog_keys_for_automatic_cleanup<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    keys: &[StoredProviderCatalogKey],
) -> Result<usize, ContractError> {
    if keys.is_empty() {
        return Ok(0);
    }

    let mut deleted_key_ids = Vec::new();
    for key in keys {
        if delete_provider_catalog_key_for_automatic_cleanup(state, provider, key).await? {
            clear_admin_provider_pool_cooldown(state, &provider.id, &key.id).await;
            reset_admin_provider_pool_cost(state, &provider.id, &key.id).await;
            deleted_key_ids.push(key.id.clone());
        }
    }
    if !deleted_key_ids.is_empty() {
        state
            .cleanup_deleted_provider_catalog_refs(&provider.id, false, &[], &deleted_key_ids)
            .await?;
    }

    Ok(deleted_key_ids.len())
}

/// One key, by id — or by credential CAS when the provider stores one.
async fn delete_provider_catalog_key_for_automatic_cleanup<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    key: &StoredProviderCatalogKey,
) -> Result<bool, ContractError> {
    if !provider_requires_credential_cas_cleanup(provider) {
        return state.delete_provider_catalog_key(&key.id).await;
    }
    state
        .compare_and_delete_provider_catalog_key_oauth_credential(
            &ProviderCatalogKeyOAuthCredentialCasDelete {
                key_id: key.id.clone(),
                expected_encrypted_auth_config: key.encrypted_auth_config.clone(),
                expected_credential: ProviderCatalogKeyOAuthCredentialFence {
                    encrypted_api_key: key.encrypted_api_key.clone(),
                    auth_type: key.auth_type.clone(),
                    provider_id: key.provider_id.clone(),
                    provider_type: provider.provider_type.clone(),
                },
                expected_upstream_metadata_namespace: None,
            },
        )
        .await
}

/// `POST …/pool/batch-action` — enable, disable, proxy, settings, fingerprint or delete. Every
/// action but `delete` is one field rewrite over the same rows, so the batch is built first and
/// written once: ten separate writes would rebuild the routing caches ten times and expose a
/// half-applied batch.
pub async fn build_admin_pool_batch_action_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    payload: aether_admin_values::provider::pool::AdminPoolBatchActionRequest,
) -> Result<Response<Body>, ContractError> {
    use aether_admin_values::provider::pool::AdminPoolBatchActionKind;

    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id.to_string()))
        .await?
        .into_iter()
        .next()
    else {
        return Ok((
            http::StatusCode::NOT_FOUND,
            Json(json!({ "detail": format!("Provider {provider_id} 不存在") })),
        )
            .into_response());
    };

    let plan = match admin_provider_pool_pure::build_admin_pool_batch_action_plan(payload) {
        Ok(plan) => plan,
        Err(detail) => {
            return Ok((
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": detail })),
            )
                .into_response());
        }
    };

    let keys = state
        .read_provider_catalog_keys_by_ids(&plan.key_ids)
        .await?
        .into_iter()
        .filter(|key| key.provider_id == provider.id)
        .collect::<Vec<_>>();

    if plan.action == AdminPoolBatchActionKind::Delete {
        let deleted_key_ids = keys.iter().map(|key| key.id.clone()).collect::<Vec<_>>();
        for key in &keys {
            clear_admin_provider_pool_cooldown(state, &provider.id, &key.id).await;
            reset_admin_provider_pool_cost(state, &provider.id, &key.id).await;
        }

        let mut affected = 0usize;
        for key_id in &deleted_key_ids {
            if state.delete_provider_catalog_key(key_id).await? {
                affected = affected.saturating_add(1);
            }
        }
        state
            .cleanup_deleted_provider_catalog_refs(&provider.id, false, &[], &deleted_key_ids)
            .await?;

        return Ok(Json(
            admin_provider_pool_pure::build_admin_pool_batch_action_result_payload(
                affected,
                plan.action_label,
            ),
        )
        .into_response());
    }

    let mut updated_keys = Vec::with_capacity(keys.len());
    for mut key in keys {
        match plan.action {
            AdminPoolBatchActionKind::Enable => key.is_active = true,
            AdminPoolBatchActionKind::Disable => key.is_active = false,
            AdminPoolBatchActionKind::ClearProxy => key.proxy = None,
            AdminPoolBatchActionKind::SetProxy => key.proxy = plan.proxy_payload.clone(),
            AdminPoolBatchActionKind::UpdateSettings => {
                if let Some(settings) = plan.settings_payload.as_ref() {
                    admin_provider_pool_pure::apply_admin_pool_key_settings(&mut key, settings)
                        .map_err(ContractError::Internal)?;
                }
            }
            AdminPoolBatchActionKind::RegenerateFingerprint => {
                key.fingerprint =
                    Some(aether_provider_transport::claude_code::generate_random_fingerprint())
            }
            AdminPoolBatchActionKind::Delete => unreachable!(),
        }
        updated_keys.push(key);
    }
    let affected = state
        .update_provider_catalog_keys(&updated_keys)
        .await?
        .map(|keys| keys.len())
        .unwrap_or(0);

    Ok(Json(
        admin_provider_pool_pure::build_admin_pool_batch_action_result_payload(
            affected,
            plan.action_label,
        ),
    )
    .into_response())
}

/// `POST …/pool/batch-update` — one patch applied to many keys. Applied per key, then written once.
/// `learned_rpm_limit` moves through its own CAS, because the adaptive state is the request path's;
/// one model fetch covers the keys whose filters moved.
pub async fn build_admin_pool_batch_update_response<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    payload: AdminProviderKeyBatchUpdateRequest,
) -> Result<Response<Body>, ContractError> {
    let Some(provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&provider_id.to_string()))
        .await?
        .into_iter()
        .next()
    else {
        return Ok((
            http::StatusCode::NOT_FOUND,
            Json(json!({ "detail": format!("Provider {provider_id} 不存在") })),
        )
            .into_response());
    };

    let requested_key_ids = payload
        .key_ids
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect::<BTreeSet<_>>();
    if requested_key_ids.is_empty() {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(json!({ "detail": "key_ids 不能为空" })),
        )
            .into_response());
    }

    let patch = match parse_admin_provider_key_batch_update_patch(payload.patch) {
        Ok(patch) => patch,
        Err(detail) => {
            return Ok((
                http::StatusCode::BAD_REQUEST,
                Json(json!({ "detail": detail })),
            )
                .into_response());
        }
    };

    let provider_ids = vec![provider.id.clone()];
    let existing_keys = state
        .list_provider_catalog_keys_by_provider_ids(&provider_ids)
        .await?;
    let keys_by_id = existing_keys
        .iter()
        .map(|key| (key.id.clone(), key))
        .collect::<BTreeMap<_, _>>();
    let missing_key_ids = requested_key_ids
        .iter()
        .filter(|key_id| !keys_by_id.contains_key(*key_id))
        .cloned()
        .collect::<Vec<_>>();
    if !missing_key_ids.is_empty() {
        return Ok((
            http::StatusCode::BAD_REQUEST,
            Json(json!({
                "detail": format!(
                    "以下密钥不存在或不属于当前 Provider: {}",
                    missing_key_ids.join(", ")
                )
            })),
        )
            .into_response());
    }

    let mut staged_updates = Vec::with_capacity(requested_key_ids.len());
    for key_id in &requested_key_ids {
        let existing = keys_by_id
            .get(key_id)
            .expect("validated provider key should exist");
        let typed_patch = AdminProviderKeyUpdatePatch::from_object(patch.clone())
            .expect("validated batch patch should remain parseable");
        let updated = match build_admin_update_provider_key_record_with_existing_keys(
            state,
            &provider,
            existing,
            &existing_keys,
            typed_patch,
        ) {
            Ok(updated) => updated,
            Err(detail) => {
                return Ok((
                    http::StatusCode::BAD_REQUEST,
                    Json(json!({
                        "detail": format!("密钥 {} 配置无效: {detail}", existing.name)
                    })),
                )
                    .into_response());
            }
        };
        staged_updates.push(((*existing).clone(), updated));
    }

    let model_fetch_key_ids = staged_updates
        .iter()
        .filter(|(existing, updated)| {
            admin_provider_key_update_requires_immediate_model_fetch(existing, updated)
        })
        .map(|(_, updated)| updated.id.clone())
        .collect::<BTreeSet<_>>();

    let staged_records = staged_updates
        .iter()
        .map(|(_, updated)| updated.clone())
        .collect::<Vec<_>>();
    let Some(mut updated_keys) = state.update_provider_catalog_keys(&staged_records).await? else {
        return Ok((
            http::StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "detail": "Provider 密钥写入能力不可用" })),
        )
            .into_response());
    };

    for (existing, requested) in &staged_updates {
        if requested.learned_rpm_limit == existing.learned_rpm_limit {
            continue;
        }
        let Some(reloaded) = crate::request::catalog::set_provider_catalog_key_learned_rpm_limit(
            state,
            &requested.id,
            requested.learned_rpm_limit,
            requested.updated_at,
        )
        .await?
        else {
            return Ok((
                http::StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "detail": format!("Provider 密钥 {} 已不存在", requested.id) })),
            )
                .into_response());
        };
        if let Some(updated) = updated_keys.iter_mut().find(|key| key.id == requested.id) {
            *updated = reloaded;
        }
    }

    if let Some(pool_config) = crate::pool::config::admin_provider_pool_config(&provider) {
        let now_unix_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let score_ensure_budget = (pool_config.score_fallback_scan_limit as usize).clamp(1, 50_000);
        if ensure_key_pool_scores_for_keys(
            state,
            &provider,
            &pool_config,
            &updated_keys,
            now_unix_secs,
            score_ensure_budget,
        )
        .await
        .is_err()
        {
            tracing::debug!(
                provider_id = %provider.id,
                updated_keys = updated_keys.len(),
                error_category = "pool_score_repository_unavailable",
                "gateway admin provider key batch update: failed to seed pool score rows"
            );
        }
    }

    let model_sync = if model_fetch_key_ids.is_empty() {
        Value::Null
    } else {
        let requested = model_fetch_key_ids.len();
        match state
            .perform_model_fetch_for_keys(&provider.id, &model_fetch_key_ids)
            .await
        {
            Ok(summary) => json!({
                "requested": requested,
                "attempted": summary.attempted,
                "succeeded": summary.succeeded,
                "failed": summary.failed,
                "skipped": summary.skipped,
            }),
            Err(_) => build_model_sync_failure_payload(requested),
        }
    };

    let affected = updated_keys.len();
    Ok(Json(json!({
        "affected": affected,
        "message": format!("已更新 {affected} 个密钥"),
        "model_sync": model_sync,
    }))
    .into_response())
}

/// Upsert the pool-score rows `keys` are missing, up to `max_upserts` of them. The same loop as
/// `endpoint_keys::pool_scores::ensure_key_pool_scores_for_keys`. A failure is a debug log rather
/// than a request error: the key works, and the pool's fallback scan creates the row on demand.
async fn ensure_key_pool_scores_for_keys<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    pool_config: &AdminProviderPoolConfig,
    keys: &[StoredProviderCatalogKey],
    now_unix_secs: u64,
    max_upserts: usize,
) -> Result<usize, ContractError> {
    if max_upserts == 0
        || keys.is_empty()
        || !state.data().has_pool_score_reader()
        || !state.data().has_pool_score_writer()
    {
        return Ok(0);
    }

    let keys = keys
        .iter()
        .filter(|key| key.is_active && key.provider_id == provider.id)
        .collect::<Vec<_>>();
    if keys.is_empty() {
        return Ok(0);
    }

    let build_items = keys
        .into_iter()
        .take(max_upserts)
        .map(|key| {
            let draft = crate::oauth_quota::build_provider_key_pool_score_upsert(
                key,
                provider.provider_type.as_str(),
                None,
                now_unix_secs,
                pool_config.score_rules,
            );
            (key, draft.id)
        })
        .collect::<Vec<_>>();
    if build_items.is_empty() {
        return Ok(0);
    }

    let existing_score_ids = state
        .data()
        .get_pool_member_scores_by_ids(&GetPoolMemberScoresByIdsQuery {
            ids: build_items
                .iter()
                .map(|(_, score_id)| score_id.clone())
                .collect(),
        })
        .await
        .unwrap_or_else(|err| {
            tracing::debug!(
                provider_id = %provider.id,
                error = ?err,
                "gateway admin provider key batch update: failed to read existing pool scores by id"
            );
            Vec::new()
        })
        .into_iter()
        .map(|score| score.id)
        .collect::<BTreeSet<_>>();

    let mut upserted = 0usize;
    for (key, score_id) in &build_items {
        if existing_score_ids.contains(score_id) {
            continue;
        }
        let upsert = crate::oauth_quota::build_provider_key_pool_score_upsert(
            key,
            provider.provider_type.as_str(),
            None,
            now_unix_secs,
            pool_config.score_rules,
        );
        if state
            .data()
            .upsert_pool_member_score(upsert)
            .await
            .map_err(data_layer_error)?
            .is_some()
        {
            upserted = upserted.saturating_add(1);
        }
    }

    Ok(upserted)
}

#[cfg(test)]
mod tests {
    use super::{build_model_sync_failure_payload, provider_requires_credential_cas_cleanup};
    use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogProvider;

    fn provider(provider_type: &str) -> StoredProviderCatalogProvider {
        StoredProviderCatalogProvider::new(
            format!("provider-{provider_type}"),
            provider_type.to_string(),
            None,
            provider_type.to_string(),
        )
        .expect("provider should build")
    }

    #[test]
    fn codex_automatic_cleanup_uses_credential_cas() {
        assert!(provider_requires_credential_cas_cleanup(&provider("codex")));
        assert!(provider_requires_credential_cas_cleanup(&provider("CoDeX")));
        assert!(!provider_requires_credential_cas_cleanup(&provider("kiro")));
    }

    #[test]
    fn model_sync_failure_payload_does_not_accept_internal_error_details() {
        assert_eq!(
            build_model_sync_failure_payload(3),
            serde_json::json!({
                "requested": 3,
                "attempted": 0,
                "succeeded": 0,
                "failed": 3,
                "skipped": 0,
                "error": "Model synchronization failed",
            })
        );
    }
}
