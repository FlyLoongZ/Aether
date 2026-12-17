//! The global-model providers page.
//!
//! This is the only payload builder in `global` that needs the host: it
//! join provider-model rows against the provider catalogue, and that catalogue's
//! reads open each provider's stored proxy envelope
//! (`ProviderHost::list_provider_catalog_providers` /
//! `::read_provider_catalog_providers_by_ids`). The data-layer read alone would hand back
//! ciphertext where the payload renders `provider_name` out of an opened row.
//!
//! The app spelled `value_contains_string` / `value_contains_embedding_metadata`
//! again in this file; the crate reuses [`crate::payloads`]' single copy.

use crate::host::ModelHost;
use aether_admin_api::AdminAppState;
use aether_domain_values::provider::models::{
    admin_provider_model_effective_capability, admin_provider_model_effective_input_price,
    admin_provider_model_effective_output_price,
};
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
    if !state.has_global_model_reader() || !state.has_provider_catalog_reader() {
        return None;
    }
    let global_model = state
        .get_admin_global_model_by_id(global_model_id)
        .await
        .ok()??;
    let provider_models = state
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
