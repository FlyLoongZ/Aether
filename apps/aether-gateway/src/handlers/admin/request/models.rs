//! The admin model payload builders, as `AppState` extensions.
//!
//! The bodies live in [`aether_admin_model::request::models`] and in the two
//! external-cache entry points of [`aether_admin_model::external_cache`]. The forwards
//! exist because `ProviderHost` names them by that path and their *signatures* are part
//! of the trait, so they keep both the name and the app's error type. The other
//! callers are `handlers/admin/request/system/import.rs`, which applies the
//! external-models proxy selector through the same code path as the `PUT` route, and
//! `handlers/admin/system/host.rs`, which exposes the cache clear.
//!
//! Every method is a one-liner on purpose: a behaviour change belongs in the crate, and
//! the only judgement this file makes is `ContractError → GatewayError`.

use crate::admin_api::AdminAppState;
use crate::{AppState, GatewayError};
use aether_admin_provider::shared::payloads::{
    AdminImportProviderModelsRequest, AdminProviderModelCreateRequest,
    AdminProviderModelUpdatePatch,
};
use aether_data_contracts::repository::global_models::{
    StoredAdminProviderModel, UpsertAdminProviderModelRecord,
};
use serde_json::Value;

impl AppState {
    pub(crate) async fn admin_provider_model_name_exists(
        &self,
        provider_id: &str,
        provider_model_name: &str,
        exclude_model_id: Option<&str>,
    ) -> Result<bool, GatewayError> {
        aether_admin_model::request::models::admin_provider_model_name_exists(
            aether_admin_api::AdminHostCore::data(self),
            provider_id,
            provider_model_name,
            exclude_model_id,
        )
        .await
        .map_err(GatewayError::from)
    }

    pub(crate) async fn build_admin_provider_available_source_models_payload(
        &self,
        provider_id: &str,
    ) -> Option<Value> {
        aether_admin_model::request::models::build_admin_provider_available_source_models_payload(
            &AdminAppState::new(self),
            provider_id,
        )
        .await
    }

    pub(crate) async fn build_admin_provider_model_create_record(
        &self,
        provider_id: &str,
        payload: AdminProviderModelCreateRequest,
    ) -> Result<UpsertAdminProviderModelRecord, String> {
        aether_admin_model::request::models::build_admin_provider_model_create_record(
            aether_admin_api::AdminHostCore::data(self),
            provider_id,
            payload,
        )
        .await
    }

    pub(crate) async fn build_admin_provider_model_update_record(
        &self,
        existing: &StoredAdminProviderModel,
        patch: AdminProviderModelUpdatePatch,
    ) -> Result<UpsertAdminProviderModelRecord, String> {
        aether_admin_model::request::models::build_admin_provider_model_update_record(
            aether_admin_api::AdminHostCore::data(self),
            existing,
            patch,
        )
        .await
    }

    pub(crate) async fn build_admin_import_provider_models_payload(
        &self,
        provider_id: &str,
        payload: AdminImportProviderModelsRequest,
    ) -> Result<Value, String> {
        aether_admin_model::request::models::build_admin_import_provider_models_payload(
            &AdminAppState::new(self),
            provider_id,
            payload,
        )
        .await
    }

    pub(crate) async fn build_admin_batch_assign_global_models_payload(
        &self,
        provider_id: &str,
        global_model_ids: Vec<String>,
    ) -> Result<Value, String> {
        aether_admin_model::request::models::build_admin_batch_assign_global_models_payload(
            &AdminAppState::new(self),
            provider_id,
            global_model_ids,
        )
        .await
    }

    pub(crate) async fn clear_admin_external_models_cache(&self) -> Result<Value, GatewayError> {
        aether_admin_model::external_cache::clear_admin_external_models_cache(&AdminAppState::new(
            self,
        ))
        .await
        .map_err(GatewayError::from)
    }
}
