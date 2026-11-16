//! The global-model providers page and the routing catalogue.
//!
//! Ported from `handlers/admin/model/global/providers.rs`. These two are the only
//! payload builders in `global` that need the host: both join provider-model rows
//! against the provider catalogue, and that catalogue's reads open each provider's
//! stored proxy envelope (`ProviderHost::list_provider_catalog_providers` /
//! `::read_provider_catalog_providers_by_ids`). `data()` alone would hand back
//! ciphertext where the payload renders `provider_name` out of an opened row.
//!
//! The app spelled `value_contains_string` / `value_contains_embedding_metadata`
//! again in this file; the crate reuses [`crate::payloads`]' single copy.

use crate::global::helpers::build_admin_global_model_price_range;
use crate::host::ModelHost;
use crate::payloads::{
    admin_provider_model_effective_capability, admin_provider_model_effective_input_price,
    admin_provider_model_effective_output_price, value_contains_embedding_metadata,
};
use aether_admin_api::AdminAppState;
use aether_data_contracts::repository::global_models::AdminGlobalModelListQuery;
use serde_json::json;
use std::collections::BTreeMap;

/// One global model's provider assignments, sorted by provider name.
pub(crate) async fn build_admin_global_model_providers_payload<H>(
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
        .list_admin_provider_models_by_global_model_id(&global_model.id)
        .await
        .ok()?;
    let provider_ids = provider_models
        .iter()
        .map(|model| model.provider_id.clone())
        .collect::<Vec<_>>();
    let provider_by_id = state
        .read_provider_catalog_providers_by_ids(&provider_ids)
        .await
        .ok()?
        .into_iter()
        .map(|provider| (provider.id.clone(), provider))
        .collect::<BTreeMap<_, _>>();
    let mut providers = provider_models
        .into_iter()
        .filter_map(|model| {
            let provider = provider_by_id.get(&model.provider_id)?;
            Some(json!({
                "provider_id": provider.id,
                "provider_name": provider.name,
                "model_id": model.id,
                "target_model": model.provider_model_name,
                "input_price_per_1m": admin_provider_model_effective_input_price(&model),
                "output_price_per_1m": admin_provider_model_effective_output_price(&model),
                "price_per_request": model.price_per_request.or(model.global_model_default_price_per_request),
                "effective_tiered_pricing": model
                    .tiered_pricing
                    .clone()
                    .or(model.global_model_default_tiered_pricing.clone()),
                "supports_vision": admin_provider_model_effective_capability(&model, "vision"),
                "supports_function_calling": admin_provider_model_effective_capability(&model, "function_calling"),
                "supports_streaming": admin_provider_model_effective_capability(&model, "streaming"),
                "supports_embedding": admin_provider_model_effective_capability(&model, "embedding"),
                "is_active": model.is_active,
            }))
        })
        .collect::<Vec<_>>();
    providers.sort_by(|left, right| {
        left.get("provider_name")
            .and_then(serde_json::Value::as_str)
            .cmp(
                &right
                    .get("provider_name")
                    .and_then(serde_json::Value::as_str),
            )
    });
    let total = providers.len();
    Some(json!({
        "providers": providers,
        "total": total,
    }))
}

/// Every active global model with the providers that serve it — the console's
/// "which models can this instance route" view.
///
/// Capability flags are the *union* over the model's provider models, so a model
/// is advertised as vision-capable when any provider can do vision.
pub(crate) async fn build_admin_model_catalog_payload<H>(
    state: &AdminAppState<'_, H>,
) -> Option<serde_json::Value>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() || !state.data().has_provider_catalog_reader() {
        return None;
    }
    let global_models = state
        .data()
        .list_admin_global_models(&AdminGlobalModelListQuery {
            offset: 0,
            limit: 10_000,
            is_active: Some(true),
            search: None,
        })
        .await
        .ok()?
        .items;
    let provider_ids = state
        .list_provider_catalog_providers(false)
        .await
        .ok()?
        .into_iter()
        .map(|provider| (provider.id.clone(), provider))
        .collect::<BTreeMap<_, _>>();
    let mut models = Vec::new();
    for global_model in global_models {
        let provider_models = state
            .data()
            .list_admin_provider_models_by_global_model_id(&global_model.id)
            .await
            .ok()
            .unwrap_or_default();
        let price_range = build_admin_global_model_price_range(&global_model, &provider_models);
        let mut providers = Vec::new();
        let mut supports_vision = global_model
            .config
            .as_ref()
            .and_then(|value| value.get("vision"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let mut supports_function_calling = global_model
            .config
            .as_ref()
            .and_then(|value| value.get("function_calling"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let mut supports_streaming = global_model
            .config
            .as_ref()
            .and_then(|value| value.get("streaming"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let mut supports_embedding = global_model
            .supported_capabilities
            .as_ref()
            .is_some_and(value_contains_embedding_metadata)
            || global_model
                .config
                .as_ref()
                .is_some_and(value_contains_embedding_metadata);

        for model in provider_models {
            let Some(provider) = provider_ids.get(&model.provider_id) else {
                continue;
            };
            let effective_tiered_pricing = model
                .tiered_pricing
                .clone()
                .or_else(|| model.global_model_default_tiered_pricing.clone());
            let tier_count = effective_tiered_pricing
                .as_ref()
                .and_then(|value| value.get("tiers"))
                .and_then(serde_json::Value::as_array)
                .map(Vec::len)
                .unwrap_or(1);
            let model_supports_vision = admin_provider_model_effective_capability(&model, "vision");
            let model_supports_function_calling =
                admin_provider_model_effective_capability(&model, "function_calling");
            let model_supports_streaming =
                admin_provider_model_effective_capability(&model, "streaming");
            let model_supports_embedding =
                admin_provider_model_effective_capability(&model, "embedding");
            supports_vision |= model_supports_vision;
            supports_function_calling |= model_supports_function_calling;
            supports_streaming |= model_supports_streaming;
            supports_embedding |= model_supports_embedding;
            providers.push(json!({
                "provider_id": provider.id,
                "provider_name": provider.name,
                "model_id": model.id,
                "target_model": model.provider_model_name,
                "input_price_per_1m": admin_provider_model_effective_input_price(&model),
                "output_price_per_1m": admin_provider_model_effective_output_price(&model),
                "cache_creation_price_per_1m": serde_json::Value::Null,
                "cache_read_price_per_1m": serde_json::Value::Null,
                "cache_1h_creation_price_per_1m": serde_json::Value::Null,
                "price_per_request": model.price_per_request.or(model.global_model_default_price_per_request),
                "effective_tiered_pricing": effective_tiered_pricing,
                "tier_count": tier_count,
                "supports_vision": model_supports_vision,
                "supports_function_calling": model_supports_function_calling,
                "supports_streaming": model_supports_streaming,
                "supports_embedding": model_supports_embedding,
                "is_active": model.is_active,
            }));
        }
        providers.sort_by(|left, right| {
            left.get("provider_name")
                .and_then(serde_json::Value::as_str)
                .cmp(
                    &right
                        .get("provider_name")
                        .and_then(serde_json::Value::as_str),
                )
        });
        models.push(json!({
            "global_model_name": global_model.name,
            "display_name": global_model.display_name,
            "description": global_model
                .config
                .as_ref()
                .and_then(|value| value.get("description"))
                .and_then(serde_json::Value::as_str),
            "providers": providers,
            "price_range": price_range,
            "total_providers": providers.len(),
            "capabilities": json!({
                "supports_vision": supports_vision,
                "supports_function_calling": supports_function_calling,
                "supports_streaming": supports_streaming,
                "supports_embedding": supports_embedding,
            }),
        }));
    }
    let total = models.len();
    models.sort_by(|left, right| {
        left.get("global_model_name")
            .and_then(serde_json::Value::as_str)
            .cmp(
                &right
                    .get("global_model_name")
                    .and_then(serde_json::Value::as_str),
            )
    });
    Some(json!({
        "models": models,
        "total": total,
    }))
}
