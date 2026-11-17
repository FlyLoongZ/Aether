//! The background provider delete, and the mapping preview that explains it.
//!
//! `run_admin_provider_delete_task` disables the provider, removes the catalogue rows pointing
//! at it, then the row itself, and records progress after every stage. Stage names are the
//! console's vocabulary, carried verbatim.
//!
//! Three steps are host capabilities, not `data()` calls: catalogue writes seal and open
//! envelopes and drop routing caches; cleanup also drops the per-key pool-score members; the
//! task write goes to the process's task map, which speaks
//! [`ProviderDeleteTaskState`] — the background runtime's own type, so a stage written here
//! reads back unchanged.
//!
//! The mapping preview reads at most 200 keys and 500 models, and reuses the request path's own
//! matcher so the two cannot disagree.

use crate::host::ProviderHost;
use crate::shared::support::{
    ADMIN_PROVIDER_MAPPING_PREVIEW_FETCH_LIMIT, ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_KEYS,
    ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_MODELS,
};
use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;
use aether_data_contracts::repository::global_models::{
    AdminGlobalModelListQuery, AdminProviderModelListQuery, PublicGlobalModelQuery,
};
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use aether_gateway_handler_support::api_keys::masked_secret_display;
use aether_gateway_handler_support::provider_key_auth::provider_key_auth_config_is_agent_identity;
use aether_model_fetch::json_string_list;
use aether_task_runtime::ProviderDeleteTaskState;
use serde_json::json;

#[derive(Debug, Clone)]
struct MappingPreviewGlobalModel {
    id: String,
    name: String,
    display_name: String,
    is_active: bool,
    mappings: Vec<String>,
}

pub async fn run_admin_provider_delete_task<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    task_id: &str,
) -> Result<ProviderDeleteTaskState, ContractError> {
    let Some(mut provider) = state
        .read_provider_catalog_providers_by_ids(&[provider_id.to_string()])
        .await?
        .into_iter()
        .next()
    else {
        return Err(ContractError::Internal(format!(
            "provider {provider_id} not found for delete task"
        )));
    };

    let keys = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
        .await?;
    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
        .await?;
    let models = state
        .data()
        .list_admin_provider_models(&AdminProviderModelListQuery {
            provider_id: provider.id.clone(),
            offset: 0,
            limit: 10_000,
            is_active: None,
        })
        .await
        .unwrap_or_default();

    let mut task = ProviderDeleteTaskState {
        task_id: task_id.to_string(),
        provider_id: provider.id.clone(),
        status: "running".to_string(),
        stage: "preparing".to_string(),
        total_keys: keys.len(),
        deleted_keys: 0,
        total_endpoints: endpoints.len(),
        deleted_endpoints: 0,
        message: format!(
            "preparing delete for {} keys and {} endpoints",
            keys.len(),
            endpoints.len()
        ),
    };
    state.put_provider_delete_task(&task);

    if provider.is_active {
        provider.is_active = false;
        provider.updated_at = Some(chrono::Utc::now());
        let _ = state.update_provider_catalog_provider(&provider).await?;
    }
    task.stage = "disabling".to_string();
    task.message = "provider disabled; starting cleanup".to_string();
    state.put_provider_delete_task(&task);

    let endpoint_ids = endpoints
        .iter()
        .map(|item| item.id.clone())
        .collect::<Vec<_>>();
    let key_ids = keys.iter().map(|item| item.id.clone()).collect::<Vec<_>>();
    state
        .cleanup_deleted_provider_catalog_refs(&provider.id, true, &endpoint_ids, &key_ids)
        .await?;

    task.stage = "deleting_models".to_string();
    task.message = format!("deleting {} provider models", models.len());
    state.put_provider_delete_task(&task);
    for model in &models {
        let _ = state
            .delete_admin_provider_model(&provider.id, &model.id)
            .await?;
    }

    task.stage = "deleting_keys".to_string();
    task.message = "deleting provider keys".to_string();
    state.put_provider_delete_task(&task);
    for key in &keys {
        if state.delete_provider_catalog_key(&key.id).await? {
            task.deleted_keys += 1;
            task.message = format!("deleted {} / {} keys", task.deleted_keys, task.total_keys);
            state.put_provider_delete_task(&task);
        }
    }

    task.stage = "deleting_endpoints".to_string();
    task.message = "deleting provider endpoints".to_string();
    state.put_provider_delete_task(&task);
    for endpoint in &endpoints {
        if state.delete_provider_catalog_endpoint(&endpoint.id).await? {
            task.deleted_endpoints += 1;
            task.message = format!(
                "deleted {} / {} endpoints",
                task.deleted_endpoints, task.total_endpoints
            );
            state.put_provider_delete_task(&task);
        }
    }

    task.stage = "deleting_provider".to_string();
    task.message = "deleting provider record".to_string();
    state.put_provider_delete_task(&task);
    if !state.delete_provider_catalog_provider(&provider.id).await? {
        task.status = "failed".to_string();
        task.stage = "failed".to_string();
        task.message = "provider delete failed".to_string();
        state.put_provider_delete_task(&task);
        return Ok(task);
    }

    task.status = "completed".to_string();
    task.stage = "completed".to_string();
    task.message = format!(
        "provider deleted: keys={}, endpoints={}",
        task.deleted_keys, task.deleted_endpoints
    );
    state.put_provider_delete_task(&task);
    Ok(task)
}

/// The `model_mappings` pattern list out of one global model's `config`.
pub fn global_model_mapping_patterns_from_config(
    config: Option<&serde_json::Value>,
) -> Vec<String> {
    config
        .and_then(serde_json::Value::as_object)
        .and_then(|config| config.get("model_mappings"))
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(ToOwned::to_owned)
        .collect()
}

/// One catalog key's API key, masked for the preview dialog.
///
/// An Agent Identity credential renders as a fixed `[Agent Identity]` token: the
/// ciphertext behind it is not a secret, and masking it read as a redacted key.
pub fn mapping_preview_masked_catalog_api_key<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key: &StoredProviderCatalogKey,
    provider_type: &str,
) -> String {
    let auth_config = state.parse_catalog_auth_config_json(key);
    if provider_key_auth_config_is_agent_identity(provider_type, auth_config.as_ref()) {
        return "[Agent Identity]".to_string();
    }
    let ciphertext = key.encrypted_api_key.as_deref().unwrap_or("").trim();
    if ciphertext.is_empty() {
        return "***".to_string();
    }

    crate::write::credentials::open_key_api_key(state.provider_ops_secret_key_ring(), key)
        .ok()
        .flatten()
        .map(|value| masked_secret_display(&value, 4, 4, "***"))
        .unwrap_or_else(|| "***".to_string())
}

/// One provider's key → global-model mapping, for the delete confirmation dialog.
///
/// `None` means this process cannot answer, because it has no provider-catalog or no global-model
/// reader; the route renders an empty dialog rather than an error.
pub async fn build_admin_provider_mapping_preview_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() || !state.data().has_global_model_reader() {
        return None;
    }

    let provider = state
        .read_provider_catalog_providers_by_ids(&[provider_id.to_string()])
        .await
        .ok()
        .and_then(|mut providers| providers.drain(..).next())?;

    let mut keys = state
        .list_provider_catalog_keys_by_provider_ids(std::slice::from_ref(&provider.id))
        .await
        .ok()
        .unwrap_or_default()
        .into_iter()
        .filter(|key| key.allowed_models.is_some())
        .collect::<Vec<_>>();
    let total_keys_with_allowed_models = keys.len();
    let truncated_keys =
        total_keys_with_allowed_models.saturating_sub(ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_KEYS);
    if keys.len() > ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_KEYS {
        keys.truncate(ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_KEYS);
    }

    let admin_models = state
        .data()
        .list_admin_global_models(&AdminGlobalModelListQuery {
            offset: 0,
            limit: ADMIN_PROVIDER_MAPPING_PREVIEW_FETCH_LIMIT,
            is_active: None,
            search: None,
        })
        .await
        .ok()
        .unwrap_or_else(|| {
            aether_data_contracts::repository::global_models::StoredAdminGlobalModelPage {
                items: Vec::new(),
                total: 0,
            }
        })
        .items;
    let mut models_with_mappings = admin_models
        .into_iter()
        .filter_map(|model| {
            let mappings = global_model_mapping_patterns_from_config(model.config.as_ref());
            (!mappings.is_empty()).then_some(MappingPreviewGlobalModel {
                id: model.id,
                name: model.name,
                display_name: model.display_name,
                is_active: model.is_active,
                mappings,
            })
        })
        .collect::<Vec<_>>();
    if models_with_mappings.is_empty() {
        let public_models = state
            .data()
            .list_public_global_models(&PublicGlobalModelQuery {
                offset: 0,
                limit: ADMIN_PROVIDER_MAPPING_PREVIEW_FETCH_LIMIT,
                is_active: None,
                search: None,
            })
            .await
            .ok()
            .unwrap_or_else(|| {
                aether_data_contracts::repository::global_models::StoredPublicGlobalModelPage {
                    items: Vec::new(),
                    total: 0,
                }
            })
            .items;
        models_with_mappings = public_models
            .into_iter()
            .filter_map(|model| {
                let mappings = global_model_mapping_patterns_from_config(model.config.as_ref());
                (!mappings.is_empty()).then_some(MappingPreviewGlobalModel {
                    id: model.id,
                    name: model.name.clone(),
                    display_name: model.display_name.unwrap_or(model.name),
                    is_active: model.is_active,
                    mappings,
                })
            })
            .collect::<Vec<_>>();
    }
    let total_models_with_mappings = models_with_mappings.len();
    let truncated_models =
        total_models_with_mappings.saturating_sub(ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_MODELS);
    if models_with_mappings.len() > ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_MODELS {
        models_with_mappings.truncate(ADMIN_PROVIDER_MAPPING_PREVIEW_MAX_MODELS);
    }

    if models_with_mappings.is_empty() {
        return Some(json!({
            "provider_id": provider.id,
            "provider_name": provider.name,
            "keys": [],
            "total_keys": 0,
            "total_matches": 0,
            "truncated": truncated_keys > 0 || truncated_models > 0,
            "truncated_keys": truncated_keys,
            "truncated_models": truncated_models,
        }));
    }

    let mut key_payloads = Vec::new();
    let mut total_matches = 0_u64;
    for key in keys {
        let allowed_models = json_string_list(key.allowed_models.as_ref());
        if allowed_models.is_empty() {
            continue;
        }

        let mut matching_global_models = Vec::new();
        for global_model in &models_with_mappings {
            let mut matched_models = Vec::new();
            for allowed_model in &allowed_models {
                for mapping_pattern in &global_model.mappings {
                    if aether_scheduler_core::matches_model_mapping(mapping_pattern, allowed_model)
                    {
                        matched_models.push(json!({
                            "allowed_model": allowed_model,
                            "mapping_pattern": mapping_pattern,
                        }));
                        break;
                    }
                }
            }

            if !matched_models.is_empty() {
                matching_global_models.push(json!({
                    "global_model_id": global_model.id,
                    "global_model_name": global_model.name,
                    "display_name": global_model.display_name,
                    "is_active": global_model.is_active,
                    "matched_models": matched_models,
                }));
                total_matches = total_matches.saturating_add(1);
            }
        }

        if matching_global_models.is_empty() {
            continue;
        }

        key_payloads.push(json!({
            "key_id": key.id,
            "key_name": key.name,
            "masked_key": mapping_preview_masked_catalog_api_key(
                state,
                &key,
                &provider.provider_type,
            ),
            "is_active": key.is_active,
            "allowed_models": allowed_models,
            "matching_global_models": matching_global_models,
        }));
    }

    Some(json!({
        "provider_id": provider.id,
        "provider_name": provider.name,
        "keys": key_payloads,
        "total_keys": key_payloads.len(),
        "total_matches": total_matches,
        "truncated": truncated_keys > 0 || truncated_models > 0,
        "truncated_keys": truncated_keys,
        "truncated_models": truncated_models,
    }))
}
