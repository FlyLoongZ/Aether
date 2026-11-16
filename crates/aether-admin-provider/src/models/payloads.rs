//! Shaping one provider model, and the two page payloads built around it.
//!
//! [`build_admin_provider_model_response`] adds the `model_test_capabilities`
//! block on top of the pure shaping in `aether-admin-values`. It lives in this
//! crate rather than in the values crate because the capability lookup is
//! family vocabulary ([`crate::shared::model_test_capabilities`]) that the app's
//! model *test* endpoint also uses.

use crate::host::ProviderHost;
use crate::shared::model_test_capabilities::{
    admin_provider_model_supports_image_generation, admin_provider_model_test_capabilities_payload,
};
use aether_admin_api::AdminAppState;
use aether_admin_values::provider::models as admin_provider_models_pure;
use aether_contracts::ContractError;
use aether_data_contracts::repository::global_models::{
    AdminProviderModelListQuery, StoredAdminProviderModel,
};
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogProvider;

pub(super) fn build_admin_provider_model_response(
    provider: &StoredProviderCatalogProvider,
    model: &StoredAdminProviderModel,
    now: chrono::DateTime<chrono::Utc>,
) -> serde_json::Value {
    let mut payload = admin_provider_models_pure::build_admin_provider_model_response(model, now);
    let fallback_supports_image_generation = payload
        .get("effective_supports_image_generation")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let supports_image_generation = admin_provider_model_supports_image_generation(
        &provider.provider_type,
        &model.provider_model_name,
        fallback_supports_image_generation,
    );
    if let Some(object) = payload.as_object_mut() {
        object.insert(
            "model_test_capabilities".to_string(),
            admin_provider_model_test_capabilities_payload(
                &provider.provider_type,
                &model.provider_model_name,
                supports_image_generation,
            ),
        );
    }
    payload
}

/// The model list page for one provider.
///
/// `None` conflates three outcomes the handler renders identically ("provider
/// not found", "no catalog reader", "no global-model reader") because the caller
/// answers `404 Provider {id} 不存在` to all of them — the same conflation the app
/// had before the move.
pub(super) async fn build_admin_provider_models_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    skip: usize,
    limit: usize,
    is_active: Option<bool>,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() || !state.data().has_global_model_reader() {
        return None;
    }
    let provider = state
        .read_provider_catalog_providers_by_ids(&[provider_id.to_string()])
        .await
        .ok()?
        .into_iter()
        .next()?;
    let provider_id = provider.id.clone();
    let mut models = state
        .data()
        .list_admin_provider_models(&AdminProviderModelListQuery {
            provider_id,
            is_active,
            offset: skip,
            limit,
        })
        .await
        .ok()?;
    models.sort_by(|left, right| {
        left.provider_model_name
            .cmp(&right.provider_model_name)
            .then_with(|| left.id.cmp(&right.id))
    });
    let now = chrono::Utc::now();
    Some(serde_json::Value::Array(
        models
            .iter()
            .map(|model| build_admin_provider_model_response(&provider, model, now))
            .collect(),
    ))
}

pub(super) async fn build_admin_provider_model_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    model_id: &str,
) -> Option<serde_json::Value> {
    if !state.data().has_provider_catalog_reader() || !state.data().has_global_model_reader() {
        return None;
    }
    let provider = state
        .read_provider_catalog_providers_by_ids(&[provider_id.to_string()])
        .await
        .ok()?
        .into_iter()
        .next()?;
    let model = state
        .data()
        .get_admin_provider_model(provider_id, model_id)
        .await
        .ok()??;
    let now = chrono::Utc::now();
    Some(build_admin_provider_model_response(&provider, &model, now))
}

/// Whether the provider already has a model called `provider_model_name`.
///
/// A [`ProviderHost`] call rather than a `data()` query plus a re-implemented
/// predicate: the app's `build_admin_provider_model_create_record` consults the
/// same check, and two copies would be two answers.
pub(super) async fn admin_provider_model_name_exists<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    provider_model_name: &str,
    exclude_model_id: Option<&str>,
) -> Result<bool, ContractError> {
    state
        .admin_provider_model_name_exists(provider_id, provider_model_name, exclude_model_id)
        .await
}
