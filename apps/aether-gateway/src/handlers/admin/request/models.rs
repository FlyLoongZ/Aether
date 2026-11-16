//! The admin model payload builders, as `AppState` extensions.
//!
//! The bodies live in [`aether_admin_model::request::models`] and in the two
//! external-cache entry points of [`aether_admin_model::external_cache`]. What is
//! left here is the shape the rest of the binary already calls by name:
//!
//! * `handlers/admin/provider/mod.rs` — the `ProviderHost` impl — names
//!   `AppState::admin_provider_model_name_exists`,
//!   `::build_admin_provider_model_{create,update}_record`,
//!   `::build_admin_provider_available_source_models_payload`,
//!   `::build_admin_import_provider_models_payload` and
//!   `::build_admin_batch_assign_global_models_payload`, and the *signatures* are
//!   part of that trait (`Result<bool, ContractError>` after its own `map_err`), so
//!   these forwards keep both the name and the app's error type;
//! * `handlers/admin/request/system/import.rs` names
//!   `AppState::apply_admin_external_models_config_update` (the config importer
//!   applies the external-models proxy selector through the same code path the
//!   `PUT` route uses, including its lock);
//! * `handlers/admin/system/host.rs` names
//!   `AppState::clear_admin_external_models_cache` (its `SystemHost::clear_admin_external_models_cache`
//!   is the same operation, exposed to the cache-maintenance route).
//!
//! Two methods that were here are gone rather than forwarded —
//! `read_admin_external_models_cache` and `build_admin_external_models_config_payload`.
//! Their only caller was `handlers/admin/model/catalog_routes.rs`, which now lives in
//! the crate and calls the crate functions directly, so an `AppState` forward would
//! have had no callers at all.
//!
//! `resolve_admin_global_model_by_id_or_err` is likewise gone: it was only called
//! from this file, and the crate keeps its own copy next to the builders that use it.
//!
//! Every method here is a one-liner on purpose. A behaviour change belongs in the
//! crate; the only judgement this file makes is `ContractError → GatewayError`,
//! which is the conversion the app owns.

use crate::admin_api::AdminAppState;
use crate::{AppState, GatewayError};
use aether_admin_provider::shared::payloads::{
    AdminImportProviderModelsRequest, AdminProviderModelCreateRequest,
    AdminProviderModelUpdatePatch,
};
use aether_data_contracts::repository::global_models::{
    StoredAdminProviderModel, UpsertAdminProviderModelRecord,
};
use axum::http;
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

    pub(crate) async fn apply_admin_external_models_config_update(
        &self,
        request_body: &axum::body::Bytes,
    ) -> Result<Result<Value, (http::StatusCode, Value)>, GatewayError> {
        aether_admin_model::external_cache::apply_admin_external_models_config_update(
            &AdminAppState::new(self),
            request_body,
        )
        .await
        .map_err(GatewayError::from)
    }

    pub(crate) async fn clear_admin_external_models_cache(&self) -> Result<Value, GatewayError> {
        aether_admin_model::external_cache::clear_admin_external_models_cache(&AdminAppState::new(
            self,
        ))
        .await
        .map_err(GatewayError::from)
    }
}
