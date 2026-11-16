//! The routing preview and the "assign this global model to these providers" batch.
//!
//! The family's heaviest read: for one global model it renders every provider model,
//! that provider's endpoints, and per endpoint the keys that support the endpoint's
//! api format and may serve this model, with each key's masked credential, health score
//! and per-format circuit breaker.
//! Three host capabilities appear only here: `list_provider_catalog_keys_by_provider_ids`,
//! whose rows must have their credential envelopes opened or `masked_key` renders ciphertext;
//! `provider_ops_secret_key_ring`, the masking itself; and
//! `system_default_routing_ordering_config`, the strategy the scheduler applies.
//! `matches_model_mapping` is the scheduler's own predicate, so the preview matches it exactly.

use crate::global::resolve_admin_global_model_by_id_or_err;
use crate::host::ModelHost;
use aether_admin_api::AdminAppState;
use aether_admin_observability::host::data_layer_error;
use aether_contracts::handler_values::json_string_list;
use aether_data_contracts::repository::global_models::{
    AdminProviderModelListQuery, UpsertAdminProviderModelRecord,
};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
};
use aether_gateway_handler_support::catalog::{
    masked_catalog_api_key_for_provider, provider_catalog_key_supports_format,
};
use aether_scheduler_core::{
    is_provider_key_circuit_open_at, matches_model_mapping,
    provider_key_circuit_payload_is_active_open_at, provider_key_health_score,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// The whole preview payload, or `None` when this process has no global-model or
/// provider-catalogue data layer (the route renders `503`).
pub(crate) async fn build_admin_global_model_routing_payload<H>(
    state: &AdminAppState<'_, H>,
    global_model_id: &str,
) -> Option<serde_json::Value>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() || !state.data().has_provider_catalog_reader() {
        return None;
    }
    let global_model = state
        .data()
        .get_admin_global_model_by_id(global_model_id)
        .await
        .ok()??;
    let provider_models = state
        .data()
        .list_admin_provider_models_by_global_model_id(global_model_id)
        .await
        .ok()?;
    let provider_ids = provider_models
        .iter()
        .map(|model| model.provider_id.clone())
        .collect::<Vec<_>>();
    let providers = state
        .read_provider_catalog_providers_by_ids(&provider_ids)
        .await
        .ok()?
        .into_iter()
        .map(|provider| (provider.id.clone(), provider))
        .collect::<BTreeMap<_, _>>();
    let endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(&provider_ids)
        .await
        .ok()
        .unwrap_or_default();
    let keys = state
        .list_provider_catalog_keys_by_provider_ids(&provider_ids)
        .await
        .ok()
        .unwrap_or_default();
    let mut endpoints_by_provider = BTreeMap::<String, Vec<StoredProviderCatalogEndpoint>>::new();
    for endpoint in endpoints {
        endpoints_by_provider
            .entry(endpoint.provider_id.clone())
            .or_default()
            .push(endpoint);
    }
    let mut keys_by_provider = BTreeMap::<String, Vec<StoredProviderCatalogKey>>::new();
    for key in keys {
        keys_by_provider
            .entry(key.provider_id.clone())
            .or_default()
            .push(key);
    }

    // The admin view reports the system-default routing strategy.
    let ordering_config = match state.system_default_routing_ordering_config().await {
        Ok(Some(config)) => config,
        Ok(None) | Err(_) => aether_scheduler_core::SchedulerOrderingConfig::default(),
    };
    let scheduling_mode = ordering_config.scheduling_mode_str().to_string();
    let priority_mode = ordering_config.priority_mode_str().to_string();
    let keep_priority_on_conversion = ordering_config.keep_priority_on_conversion;
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();

    let global_model_mappings = global_model
        .config
        .as_ref()
        .and_then(|value| value.get("model_mappings"))
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut providers_payload = Vec::new();
    let mut all_keys_whitelist = Vec::new();
    for model in provider_models {
        let Some(provider) = providers.get(&model.provider_id) else {
            continue;
        };
        let provider_model_mapping_names =
            provider_model_mapping_names_for_routing(model.provider_model_mappings.as_ref());
        let key_match_model_names = key_match_model_names_for_routing(
            &global_model.name,
            &model.provider_model_name,
            &provider_model_mapping_names,
        );
        let mut endpoint_payloads = Vec::new();
        let mut active_endpoints = 0usize;
        for endpoint in endpoints_by_provider
            .get(&provider.id)
            .cloned()
            .unwrap_or_default()
        {
            if endpoint.is_active {
                active_endpoints += 1;
            }
            let mut endpoint_keys = keys_by_provider
                .get(&provider.id)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|key| {
                    provider_catalog_key_supports_format(
                        key,
                        provider.provider_type.as_str(),
                        &endpoint.api_format,
                    )
                })
                .filter(|key| {
                    key_allowed_models_match_global_model_for_routing(
                        key.allowed_models.as_ref(),
                        &key_match_model_names,
                        &global_model_mappings,
                    )
                })
                .collect::<Vec<_>>();
            endpoint_keys.sort_by(|left, right| {
                left.internal_priority
                    .cmp(&right.internal_priority)
                    .then_with(|| left.id.cmp(&right.id))
            });
            let key_payloads = endpoint_keys
                .iter()
                .map(|key| {
                    let effective_rpm = key.learned_rpm_limit.or(key.rpm_limit);
                    let is_adaptive = key.rpm_limit.is_none();
                    let allowed_models = json_string_list(key.allowed_models.as_ref());
                    let circuit_breaker_formats = key
                        .circuit_breaker_by_format
                        .as_ref()
                        .and_then(serde_json::Value::as_object)
                        .map(|entries| {
                            entries
                                .iter()
                                .filter_map(|(api_format, value)| {
                                    provider_key_circuit_payload_is_active_open_at(
                                        value,
                                        now_unix_secs,
                                    )
                                    .then_some(())
                                        .map(|_| api_format.clone())
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    let next_probe_at = key
                        .circuit_breaker_by_format
                        .as_ref()
                        .and_then(serde_json::Value::as_object)
                        .and_then(|entries| entries.get(&endpoint.api_format))
                        .and_then(|value| value.get("next_probe_at"))
                        .and_then(serde_json::Value::as_str)
                        .map(ToOwned::to_owned);
                    let payload = json!({
                        "id": key.id,
                        "name": key.name,
                        "masked_key": masked_catalog_api_key_for_provider(
                            state.provider_ops_secret_key_ring(),
                            key,
                            &provider.provider_type,
                        ),
                        "is_active": key.is_active,
                        "is_adaptive": is_adaptive,
                        "effective_rpm": effective_rpm,
                        "allowed_models": allowed_models,
                        "health_score": provider_key_health_score(key, &endpoint.api_format),
                        "circuit_breaker_open": is_provider_key_circuit_open_at(key, &endpoint.api_format, now_unix_secs),
                        "circuit_breaker_formats": circuit_breaker_formats,
                        "next_probe_at": next_probe_at,
                    });
                    payload
                })
                .collect::<Vec<_>>();
            endpoint_payloads.push(json!({
                "id": endpoint.id,
                "api_format": endpoint.api_format,
                "base_url": endpoint.base_url,
                "custom_path": endpoint.custom_path,
                "format_acceptance_config": endpoint.format_acceptance_config,
                "is_active": endpoint.is_active,
                "keys": key_payloads,
                "total_keys": key_payloads.len(),
                "active_keys": key_payloads.iter().filter(|value| value["is_active"] == json!(true)).count(),
            }));
        }
        let model_mappings = model
            .provider_model_mappings
            .as_ref()
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default();
        providers_payload.push(json!({
            "id": &provider.id,
            "name": &provider.name,
            "model_id": &model.id,
            "provider_priority": provider.provider_priority,
            "enable_format_conversion": provider.enable_format_conversion,
            "keep_priority_on_conversion": provider.keep_priority_on_conversion,
            "billing_type": provider.billing_type.clone(),
            "monthly_quota_usd": provider.monthly_quota_usd,
            "monthly_used_usd": provider.monthly_used_usd,
            "is_active": provider.is_active,
            "provider_model_name": &model.provider_model_name,
            "model_mappings": model_mappings,
            "model_is_active": model.is_active,
            "endpoints": endpoint_payloads,
            "total_endpoints": endpoint_payloads.len(),
            "active_endpoints": active_endpoints,
        }));
    }

    // 与 Python 逻辑对齐：供前端实时匹配的白名单数据来自“全站活跃 Provider 的活跃 Key”
    // （仅保留配置了非空 allowed_models 的 Key），而不是仅当前 GlobalModel 关联 Provider。
    let active_providers = state
        .list_provider_catalog_providers(true)
        .await
        .ok()
        .unwrap_or_default();
    let active_provider_ids = active_providers
        .iter()
        .map(|provider| provider.id.clone())
        .collect::<Vec<_>>();
    let active_provider_metadata_by_id = active_providers
        .into_iter()
        .map(|provider| (provider.id, (provider.name, provider.provider_type)))
        .collect::<BTreeMap<_, _>>();
    let active_keys = if active_provider_ids.is_empty() {
        Vec::new()
    } else {
        state
            .list_provider_catalog_keys_by_provider_ids(&active_provider_ids)
            .await
            .ok()
            .unwrap_or_default()
    };
    for key in active_keys {
        if !key.is_active {
            continue;
        }
        let allowed_models = json_string_list(key.allowed_models.as_ref());
        if allowed_models.is_empty() {
            continue;
        }
        let (provider_name, provider_type) = active_provider_metadata_by_id
            .get(&key.provider_id)
            .cloned()
            .unwrap_or_default();
        all_keys_whitelist.push(json!({
            "key_id": key.id,
            "key_name": key.name,
            "masked_key": masked_catalog_api_key_for_provider(
                state.provider_ops_secret_key_ring(),
                &key,
                &provider_type,
            ),
            "provider_id": key.provider_id,
            "provider_name": provider_name,
            "allowed_models": allowed_models,
        }));
    }

    providers_payload.sort_by(|left, right| {
        left.get("provider_priority")
            .and_then(serde_json::Value::as_i64)
            .cmp(
                &right
                    .get("provider_priority")
                    .and_then(serde_json::Value::as_i64),
            )
            .then_with(|| {
                left.get("name")
                    .and_then(serde_json::Value::as_str)
                    .cmp(&right.get("name").and_then(serde_json::Value::as_str))
            })
    });

    let active_providers = providers_payload
        .iter()
        .filter(|provider| {
            provider["is_active"] == json!(true) && provider["model_is_active"] == json!(true)
        })
        .count();
    let total_providers = providers_payload.len();

    Some(json!({
        "global_model_id": &global_model.id,
        "global_model_name": &global_model.name,
        "display_name": &global_model.display_name,
        "is_active": global_model.is_active,
        "global_model_mappings": global_model_mappings,
        "providers": providers_payload,
        "total_providers": total_providers,
        "active_providers": active_providers,
        "scheduling_mode": scheduling_mode,
        "priority_mode": priority_mode,
        "keep_priority_on_conversion": keep_priority_on_conversion,
        "all_keys_whitelist": all_keys_whitelist,
    }))
}

/// Whether a key's `allowed_models` lets it serve a global model. `None` and `[]` mean "no
/// restriction" and keep the key: an operator who has not configured a whitelist should see
/// the key in the chain. `global_model_mappings` are matched with [`matches_model_mapping`],
/// the scheduler's own predicate.
fn key_allowed_models_match_global_model_for_routing(
    raw_allowed_models: Option<&serde_json::Value>,
    model_names: &[String],
    global_model_mappings: &[String],
) -> bool {
    let allowed_models = json_string_list(raw_allowed_models);
    if raw_allowed_models.is_none() || allowed_models.is_empty() {
        return true;
    }

    for allowed_model in allowed_models.iter().map(String::as_str).map(str::trim) {
        if allowed_model.is_empty() {
            continue;
        }
        if model_names
            .iter()
            .any(|model_name| model_name.eq_ignore_ascii_case(allowed_model))
        {
            return true;
        }
        for pattern in global_model_mappings {
            if matches_model_mapping(pattern, allowed_model) {
                return true;
            }
        }
    }

    false
}

fn provider_model_mapping_names_for_routing(
    raw_mappings: Option<&serde_json::Value>,
) -> Vec<String> {
    raw_mappings
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.as_str()
                        .or_else(|| item.get("name").and_then(serde_json::Value::as_str))
                })
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

fn key_match_model_names_for_routing(
    global_model_name: &str,
    provider_model_name: &str,
    provider_model_mapping_names: &[String],
) -> Vec<String> {
    let mut names = Vec::new();
    push_unique_model_name(&mut names, global_model_name);
    push_unique_model_name(&mut names, provider_model_name);
    for mapping_name in provider_model_mapping_names {
        push_unique_model_name(&mut names, mapping_name);
    }
    names
}

fn push_unique_model_name(names: &mut Vec<String>, value: &str) {
    let value = value.trim();
    if value.is_empty() {
        return;
    }
    if names
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(value))
    {
        return;
    }
    names.push(value.to_string());
}

/// Assign one global model to a set of providers, creating a provider model per
/// provider that lacks one. Deliberately per-provider: a missing provider, an
/// existing model or a failed create lands in `errors` and the loop continues.
/// `Err(String)` is the `400` detail for cases that abort the whole batch.
pub(crate) async fn build_admin_assign_global_model_to_providers_payload<H>(
    state: &AdminAppState<'_, H>,
    global_model_id: &str,
    provider_ids: Vec<String>,
    create_models: bool,
) -> Result<serde_json::Value, String>
where
    H: ModelHost,
{
    let global_model =
        resolve_admin_global_model_by_id_or_err(state.data(), global_model_id).await?;
    let providers = state
        .read_provider_catalog_providers_by_ids(&provider_ids)
        .await
        .map_err(|err| format!("{err:?}"))?
        .into_iter()
        .map(|provider| (provider.id.clone(), provider))
        .collect::<BTreeMap<_, _>>();

    let mut success = Vec::new();
    let mut errors = Vec::new();
    for provider_id in provider_ids {
        let provider_id = provider_id.trim().to_string();
        if provider_id.is_empty() {
            continue;
        }
        if !providers.contains_key(&provider_id) {
            errors.push(json!({
                "provider_id": provider_id,
                "error": "Provider not found",
            }));
            continue;
        }
        let exists = state
            .data()
            .list_admin_provider_models(&AdminProviderModelListQuery {
                provider_id: provider_id.clone(),
                is_active: None,
                offset: 0,
                limit: 10_000,
            })
            .await
            .map_err(|err| format!("{:?}", data_layer_error(err)))?
            .into_iter()
            .any(|model| model.global_model_id == global_model.id);
        if exists {
            errors.push(json!({
                "provider_id": provider_id,
                "error": "Model already exists",
            }));
            continue;
        }
        if !create_models {
            errors.push(json!({
                "provider_id": provider_id,
                "error": "create_models disabled",
            }));
            continue;
        }
        let record = UpsertAdminProviderModelRecord::new(
            Uuid::new_v4().to_string(),
            provider_id.clone(),
            global_model.id.clone(),
            global_model.name.clone(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            true,
            true,
            None,
        )
        .map_err(|err| err.to_string())?;
        let created = state
            .create_admin_provider_model(&record)
            .await
            .map_err(|err| format!("{err:?}"))?;
        if let Some(created) = created {
            success.push(json!({
                "provider_id": provider_id,
                "provider_model_id": created.id,
                "global_model_id": global_model.id,
            }));
        } else {
            errors.push(json!({
                "provider_id": provider_id,
                "error": "Create provider model failed",
            }));
        }
    }
    let total_success = success.len();
    let total_errors = errors.len();
    Ok(json!({
        "success": success,
        "errors": errors,
        "total_success": total_success,
        "total_errors": total_errors,
    }))
}
