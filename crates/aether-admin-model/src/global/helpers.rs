//! The lookup every global-model write path starts with, and the price range the
//! list/detail/catalogue payloads all render.
//!
//! Ported from `handlers/admin/model/global/helpers.rs`. The lookup returns
//! `Err(String)` because its message ("GlobalModel x 不存在") is the route's `404`
//! detail, not a transport failure — the crate's `Err(String)` convention.

use crate::payloads::{
    admin_provider_model_effective_input_price, admin_provider_model_effective_output_price,
    model_tiered_pricing_first_tier_value,
};
use aether_admin_observability::host::data_layer_error;
use aether_data_contracts::repository::global_models::{
    StoredAdminGlobalModel, StoredAdminProviderModel,
};
use aether_gateway_data::GatewayDataState;
use chrono::{DateTime, Utc};
use serde_json::json;

/// The row, or a `404`-shaped detail naming the missing id.
///
/// The detail keeps the app's exact shape — a `Debug` rendering of the
/// `ContractError::Internal` the data layer failure becomes — because it was the
/// app's user-visible `404`/`400` body before the move and changing it here would
/// change an API response for no gain.
pub(crate) async fn resolve_admin_global_model_by_id_or_err(
    data: &GatewayDataState,
    global_model_id: &str,
) -> Result<StoredAdminGlobalModel, String> {
    data.get_admin_global_model_by_id(global_model_id)
        .await
        .map_err(|err| format!("{:?}", data_layer_error(err)))?
        .ok_or_else(|| format!("GlobalModel {global_model_id} 不存在"))
}

pub(super) fn admin_global_models_now() -> DateTime<Utc> {
    Utc::now()
}

/// The min/max of the effective input/output prices across a global model's
/// provider models.
///
/// "Effective" means the provider model's own tiered pricing first, then its
/// global model's default tiers. When no provider model carries a price at all the
/// global model's own defaults stand in, which is how a freshly created model with
/// no providers still renders a range instead of four `null`s.
pub(super) fn build_admin_global_model_price_range(
    global_model: &StoredAdminGlobalModel,
    provider_models: &[StoredAdminProviderModel],
) -> serde_json::Value {
    let mut input_values = provider_models
        .iter()
        .filter_map(admin_provider_model_effective_input_price)
        .collect::<Vec<_>>();
    let mut output_values = provider_models
        .iter()
        .filter_map(admin_provider_model_effective_output_price)
        .collect::<Vec<_>>();

    if input_values.is_empty() {
        if let Some(value) = model_tiered_pricing_first_tier_value(
            global_model.default_tiered_pricing.as_ref(),
            "input_price_per_1m",
        ) {
            input_values.push(value);
        }
    }
    if output_values.is_empty() {
        if let Some(value) = model_tiered_pricing_first_tier_value(
            global_model.default_tiered_pricing.as_ref(),
            "output_price_per_1m",
        ) {
            output_values.push(value);
        }
    }

    json!({
        "min_input": input_values.iter().copied().reduce(f64::min),
        "max_input": input_values.iter().copied().reduce(f64::max),
        "min_output": output_values.iter().copied().reduce(f64::min),
        "max_output": output_values.iter().copied().reduce(f64::max),
    })
}
