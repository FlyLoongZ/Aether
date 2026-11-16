//! The two global-model record builders: request body in, data-layer record out.
//!
//! Ported from `handlers/admin/model/write.rs`. Both normalize and validate; the
//! create path also refuses a duplicate `name`, which it reads through
//! [`GatewayDataState`] directly — the read is one `data()` call, so it does not
//! go through the host. The update path is pure (it needs the existing row, which
//! the caller already has), so it takes no state at all.

use crate::payloads::{normalize_optional_price, normalize_required_trimmed_string};
use crate::shared::{AdminGlobalModelCreateRequest, AdminGlobalModelUpdatePatch};
use aether_admin_observability::host::data_layer_error;
use aether_contracts::handler_values::{normalize_json_object, normalize_string_list};
use aether_data_contracts::repository::global_models::{
    CreateAdminGlobalModelRecord, StoredAdminGlobalModel, UpdateAdminGlobalModelRecord,
};
use aether_gateway_data::GatewayDataState;
use serde_json::json;
use uuid::Uuid;

/// Validate a create body into a stored record, refusing a duplicate `name`.
///
/// `Err` is the user-facing `400` detail (`name 不能为空`, `GlobalModel 'x' 已存在`, …),
/// passed through verbatim by the route.
pub(crate) async fn build_admin_global_model_create_record(
    data: &GatewayDataState,
    payload: AdminGlobalModelCreateRequest,
) -> Result<CreateAdminGlobalModelRecord, String> {
    let name = normalize_required_trimmed_string(&payload.name, "name")?;
    let display_name = normalize_required_trimmed_string(&payload.display_name, "display_name")?;
    if data
        .get_admin_global_model_by_name(&name)
        .await
        .map_err(|err| format!("{:?}", data_layer_error(err)))?
        .is_some()
    {
        return Err(format!("GlobalModel '{name}' 已存在"));
    }
    let default_price_per_request = normalize_optional_price(
        payload.default_price_per_request,
        "default_price_per_request",
    )?;
    let default_tiered_pricing =
        normalize_json_object(payload.default_tiered_pricing, "default_tiered_pricing")?;
    let supported_capabilities =
        normalize_string_list(payload.supported_capabilities).map(|value| json!(value));
    let config = normalize_json_object(payload.config, "config")?;
    CreateAdminGlobalModelRecord::new(
        Uuid::new_v4().to_string(),
        name,
        display_name,
        payload.is_active.unwrap_or(true),
        default_price_per_request,
        default_tiered_pricing,
        supported_capabilities,
        config,
    )
    .map_err(|err| err.to_string())
}

/// Apply a PATCH to an existing row.
///
/// Field presence decides "keep the old value" versus "validate the new one": a
/// `null` in the body is a validation error for `display_name` and a clear for the
/// nullable fields, which is why the patch carries presence separately from the
/// deserialized payload.
pub(crate) fn build_admin_global_model_update_record(
    existing: &StoredAdminGlobalModel,
    patch: AdminGlobalModelUpdatePatch,
) -> Result<UpdateAdminGlobalModelRecord, String> {
    let (fields, payload) = patch.into_parts();
    let display_name = if fields.contains("display_name") {
        let Some(display_name) = payload.display_name.as_deref() else {
            return Err(if fields.is_null("display_name") {
                "display_name 不能为空".to_string()
            } else {
                "display_name 必须是字符串".to_string()
            });
        };
        normalize_required_trimmed_string(display_name, "display_name")?
    } else {
        existing.display_name.clone()
    };

    let default_price_per_request = if fields.contains("default_price_per_request") {
        normalize_optional_price(
            payload.default_price_per_request,
            "default_price_per_request",
        )?
    } else {
        existing.default_price_per_request
    };

    let default_tiered_pricing = if fields.contains("default_tiered_pricing") {
        normalize_json_object(payload.default_tiered_pricing, "default_tiered_pricing")?
    } else {
        existing.default_tiered_pricing.clone()
    };

    let supported_capabilities = if fields.contains("supported_capabilities") {
        normalize_string_list(payload.supported_capabilities).map(|value| json!(value))
    } else {
        existing.supported_capabilities.clone()
    };

    let config = if fields.contains("config") {
        normalize_json_object(payload.config, "config")?
    } else {
        existing.config.clone()
    };

    UpdateAdminGlobalModelRecord::new(
        existing.id.clone(),
        display_name,
        payload.is_active.unwrap_or(existing.is_active),
        default_price_per_request,
        default_tiered_pricing,
        supported_capabilities,
        config,
    )
    .map_err(|err| err.to_string())
}
