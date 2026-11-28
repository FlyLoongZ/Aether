use std::time::Duration;

use aether_contracts::{ExecutionPlan, ExecutionResult, ProxySnapshot};
use aether_data_contracts::repository::candidates::{
    StoredRequestCandidate, UpsertRequestCandidateRecord,
};
use aether_data_contracts::repository::global_models::{
    AdminGlobalModelListQuery, AdminProviderModelListQuery, StoredAdminGlobalModelPage,
    StoredAdminProviderModel, UpsertAdminProviderModelRecord,
};
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogUpstreamMetadataNamespaceUpdate, StoredProviderCatalogEndpoint,
    StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::quota::StoredProviderQuotaSnapshot;
use aether_data_contracts::DataLayerError;
use aether_model_fetch::{
    aggregate_models_for_cache, build_antigravity_load_code_assist_plan, merge_upstream_metadata,
    model_fetch_interval_minutes, ModelFetchAssociationStore, ModelFetchTransportRuntime,
};
use aether_scheduler_core::SchedulerAffinityTarget;
use async_trait::async_trait;
use serde_json::Value;
use tracing::{debug, warn};

use super::{AppState, GatewayError};
use crate::clock::current_unix_secs;
use crate::execution_runtime;
use crate::model_fetch::{CodexCatalogRuntime, ModelFetchRuntimeState};
use crate::request_candidate_runtime::{
    RequestCandidateRuntimeCapabilityReader, RequestCandidateRuntimeReader,
    RequestCandidateRuntimeWriter,
};
use aether_provider_transport::{GatewayProviderTransportSnapshot, LocalResolvedOAuthRequestAuth};
use aether_scheduler_core::SchedulerRuntimeState;

const MODEL_FETCH_RESPONSE_BODY_LIMIT_BYTES: usize = 8 * 1024 * 1024;

#[async_trait]
impl aether_provider_transport::ProviderTransportSnapshotSource for AppState {
    fn encryption_key(&self) -> Option<&str> {
        AppState::encryption_key(self)
    }

    async fn list_provider_catalog_providers_by_ids(
        &self,
        ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogProvider>, DataLayerError> {
        self.read_provider_catalog_providers_by_ids(ids)
            .await
            .map_err(provider_transport_snapshot_data_error)
    }

    async fn list_provider_catalog_endpoints_by_ids(
        &self,
        ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, DataLayerError> {
        self.read_provider_catalog_endpoints_by_ids(ids)
            .await
            .map_err(provider_transport_snapshot_data_error)
    }

    async fn list_provider_catalog_keys_by_ids(
        &self,
        ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, DataLayerError> {
        self.read_provider_catalog_keys_by_ids(ids)
            .await
            .map_err(provider_transport_snapshot_data_error)
    }
}

fn provider_transport_snapshot_data_error(error: GatewayError) -> DataLayerError {
    DataLayerError::UnexpectedValue(error.into_message())
}

impl AppState {
    pub(crate) async fn hydrate_antigravity_project_metadata_for_transport(
        &self,
        transport: &GatewayProviderTransportSnapshot,
    ) -> Option<GatewayProviderTransportSnapshot> {
        if !aether_provider_transport::antigravity::is_antigravity_provider_transport(transport) {
            return None;
        }
        if matches!(
            aether_provider_transport::antigravity::resolve_local_antigravity_request_auth(
                transport
            ),
            aether_provider_transport::antigravity::AntigravityRequestAuthSupport::Supported(_)
        ) {
            return Some(transport.clone());
        }

        let plan = match build_antigravity_load_code_assist_plan(self, transport).await {
            Ok(plan) => plan,
            Err(err) => {
                warn!(
                    provider_id = %transport.provider.id,
                    endpoint_id = %transport.endpoint.id,
                    key_id = %transport.key.id,
                    error = %err,
                    "antigravity project metadata hydration failed"
                );
                return None;
            }
        };
        let result =
            match execution_runtime::execute_execution_runtime_sync_plan(self, None, &plan).await {
                Ok(result) => result,
                Err(err) => {
                    warn!(
                        provider_id = %transport.provider.id,
                        endpoint_id = %transport.endpoint.id,
                        key_id = %transport.key.id,
                        error = ?err,
                        "antigravity project metadata hydration request failed"
                    );
                    return None;
                }
            };
        if !(200..300).contains(&result.status_code) {
            warn!(
                provider_id = %transport.provider.id,
                endpoint_id = %transport.endpoint.id,
                key_id = %transport.key.id,
                status_code = result.status_code,
                "antigravity project metadata hydration returned non-success status"
            );
            return None;
        }
        let Some(project_id) = result
            .body
            .as_ref()
            .and_then(|body| body.json_body.as_ref())
            .and_then(extract_antigravity_load_code_assist_project_id)
        else {
            warn!(
                provider_id = %transport.provider.id,
                endpoint_id = %transport.endpoint.id,
                key_id = %transport.key.id,
                "antigravity project metadata hydration response missing project"
            );
            return None;
        };
        let upstream_metadata = serde_json::json!({
            "antigravity": {
                "project_id": project_id,
                "updated_at": current_unix_secs(),
            }
        });
        let merged_metadata =
            merge_upstream_metadata(transport.key.upstream_metadata.as_ref(), &upstream_metadata);

        let mut hydrated = transport.clone();
        hydrated.key.upstream_metadata = Some(merged_metadata.clone());
        if !matches!(
            aether_provider_transport::antigravity::resolve_local_antigravity_request_auth(
                &hydrated
            ),
            aether_provider_transport::antigravity::AntigravityRequestAuthSupport::Supported(_)
        ) {
            return None;
        }

        if let Err(err) = self
            .update_provider_catalog_key_upstream_metadata(
                &transport.key.id,
                Some(&merged_metadata),
                Some(current_unix_secs()),
            )
            .await
        {
            warn!(
                provider_id = %transport.provider.id,
                endpoint_id = %transport.endpoint.id,
                key_id = %transport.key.id,
                error = ?err,
                "antigravity project metadata hydration could not persist metadata"
            );
        }

        Some(hydrated)
    }
}

fn extract_antigravity_load_code_assist_project_id(value: &Value) -> Option<String> {
    let raw = value
        .get("cloudaicompanionProject")
        .or_else(|| value.get("cloudAiCompanionProject"))?;
    if let Some(project_id) = raw
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Some(project_id.to_string());
    }
    raw.as_object()
        .and_then(|object| {
            object
                .get("id")
                .or_else(|| object.get("project_id"))
                .or_else(|| object.get("projectId"))
        })
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

#[async_trait]
impl ModelFetchTransportRuntime for AppState {
    async fn resolve_local_oauth_request_auth(
        &self,
        transport: &GatewayProviderTransportSnapshot,
    ) -> Result<Option<LocalResolvedOAuthRequestAuth>, String> {
        AppState::resolve_local_oauth_request_auth(self, transport)
            .await
            .map_err(GatewayError::into_message)
    }

    async fn resolve_model_fetch_proxy(
        &self,
        transport: &GatewayProviderTransportSnapshot,
    ) -> Option<ProxySnapshot> {
        self.resolve_transport_proxy_snapshot(transport).await
    }

    async fn execute_model_fetch_execution_plan(
        &self,
        plan: &ExecutionPlan,
    ) -> Result<ExecutionResult, String> {
        let bounded_plan =
            aether_gateway_upstream_transport::transport::with_upstream_response_body_limit(
                plan,
                MODEL_FETCH_RESPONSE_BODY_LIMIT_BYTES,
            );
        execution_runtime::execute_execution_runtime_sync_plan(self, None, &bounded_plan)
            .await
            .map_err(GatewayError::into_message)
    }
}

#[async_trait]
impl CodexCatalogRuntime for AppState {
    fn codex_catalog_runtime_state(&self) -> &aether_runtime_state::RuntimeState {
        self.runtime_state.as_ref()
    }

    /// `cfg(test)` is correct **here**: this crate is the one under test, so the
    /// flag is set for its own test targets. The catalog implementation cannot
    /// do this itself — it is a dependency, and dependencies are always compiled
    /// without `cfg(test)`. That asymmetry is exactly why the timings are
    /// injected instead of being constants gated on `cfg(test)`.
    ///
    /// External `testkit` harnesses are not `cfg(test)`, so they opt in through
    /// [`crate::AppState::with_compressed_codex_catalog_timings_for_testkit`].
    fn codex_catalog_timings(&self) -> aether_model_fetch::CodexCatalogTimings {
        #[cfg(any(test, feature = "testkit"))]
        if let Some(timings) = self.codex_catalog_timings_override {
            return timings;
        }
        #[cfg(test)]
        {
            aether_model_fetch::CodexCatalogTimings::for_tests()
        }
        #[cfg(not(test))]
        {
            aether_model_fetch::CodexCatalogTimings::default()
        }
    }

    async fn read_codex_catalog_transport_snapshot(
        &self,
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
    ) -> Result<Option<GatewayProviderTransportSnapshot>, String> {
        self.read_provider_transport_snapshot(provider_id, endpoint_id, key_id)
            .await
            .map_err(GatewayError::into_message)
    }

    async fn read_codex_catalog_credential_scope_strong(
        &self,
        provider_id: &str,
        key_id: &str,
    ) -> Result<Option<String>, String> {
        let Some(key) = self
            .list_provider_catalog_keys_by_ids_strong(&[key_id.to_string()])
            .await
            .map_err(GatewayError::into_message)?
            .into_iter()
            .find(|key| key.id == key_id && key.provider_id == provider_id && key.is_active)
        else {
            return Ok(None);
        };

        if let Some(scope) =
            crate::model_fetch::codex_catalog_credential_scope_from_stored_key(&key, None, None)
        {
            return Ok(Some(scope));
        }

        let decrypted_auth_config = self
            .decrypt_provider_catalog_key_auth_config(&key)
            .map_err(GatewayError::into_message)?;
        let decrypted_api_key = self
            .decrypt_provider_catalog_key_api_key(&key)
            .map_err(GatewayError::into_message)?;

        Ok(
            crate::model_fetch::codex_catalog_credential_scope_from_stored_key(
                &key,
                decrypted_auth_config.as_deref(),
                decrypted_api_key.as_deref(),
            ),
        )
    }
}

#[async_trait]
impl ModelFetchRuntimeState for AppState {
    fn has_provider_catalog_data_reader(&self) -> bool {
        AppState::has_provider_catalog_data_reader(self)
    }

    fn has_provider_catalog_data_writer(&self) -> bool {
        AppState::has_provider_catalog_data_writer(self)
    }

    async fn list_provider_catalog_providers(
        &self,
        active_only: bool,
    ) -> Result<Vec<StoredProviderCatalogProvider>, aether_contracts::ContractError> {
        AppState::list_provider_catalog_providers(self, active_only)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn list_provider_catalog_providers_for_model_fetch(
        &self,
        active_only: bool,
    ) -> Result<Vec<StoredProviderCatalogProvider>, aether_contracts::ContractError> {
        self.data
            .list_provider_catalog_providers(active_only)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn list_provider_catalog_endpoints_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, aether_contracts::ContractError> {
        AppState::list_provider_catalog_endpoints_by_provider_ids(self, provider_ids)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn list_provider_catalog_endpoints_for_model_fetch(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogEndpoint>, aether_contracts::ContractError> {
        self.data
            .list_provider_catalog_endpoints_by_provider_ids(provider_ids)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn list_provider_catalog_keys_for_model_fetch(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, String> {
        self.data
            .list_provider_catalog_keys_by_provider_ids(provider_ids)
            .await
            .map_err(|err| err.to_string())
    }

    async fn read_provider_transport_snapshot(
        &self,
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
    ) -> Result<Option<GatewayProviderTransportSnapshot>, aether_contracts::ContractError> {
        AppState::read_provider_transport_snapshot(self, provider_id, endpoint_id, key_id)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn read_recent_codex_catalog_client_version(
        &self,
        provider_id: &str,
        key_id: &str,
    ) -> Option<String> {
        crate::model_fetch::read_codex_management_catalog(self, provider_id, key_id)
            .await
            .map(|catalog| catalog.client_version)
    }

    async fn update_provider_catalog_key_model_fetch_state(
        &self,
        key_id: &str,
        allowed_models: Option<&Value>,
        last_models_fetch_at_unix_secs: Option<u64>,
        last_models_fetch_error: Option<&str>,
        updated_at: Option<u64>,
    ) -> Result<(), aether_contracts::ContractError> {
        AppState::update_provider_catalog_key_model_fetch_state(
            self,
            key_id,
            allowed_models,
            last_models_fetch_at_unix_secs,
            last_models_fetch_error,
            updated_at,
        )
        .await
        .map_err(GatewayError::into_contract_error)?;
        Ok(())
    }

    async fn update_provider_catalog_key_model_fetch_success(
        &self,
        key_id: &str,
        allowed_models: Option<&Value>,
        last_models_fetch_at_unix_secs: u64,
        upstream_metadata_updates: &[ProviderCatalogUpstreamMetadataNamespaceUpdate],
        updated_at: Option<u64>,
    ) -> Result<(), aether_contracts::ContractError> {
        AppState::update_provider_catalog_key_model_fetch_success(
            self,
            key_id,
            allowed_models,
            last_models_fetch_at_unix_secs,
            upstream_metadata_updates,
            updated_at,
        )
        .await
        .map_err(GatewayError::into_contract_error)?;
        Ok(())
    }

    async fn write_upstream_models_cache(
        &self,
        provider_id: &str,
        key_id: &str,
        cached_models: &[Value],
    ) {
        let models = aggregate_models_for_cache(cached_models);
        if models.is_empty() {
            return;
        }
        let Ok(serialized) = serde_json::to_string(&models) else {
            return;
        };
        let cache_key = format!("upstream_models:{provider_id}:{key_id}");
        if let Err(err) = self
            .runtime_state
            .kv_set(
                &cache_key,
                serialized,
                Some(std::time::Duration::from_secs(
                    model_fetch_interval_minutes().saturating_mul(60),
                )),
            )
            .await
        {
            debug!(
                provider_id = %provider_id,
                key_id = %key_id,
                error = %err,
                "gateway model fetch cache write failed"
            );
        }
    }
}

#[async_trait]
impl ModelFetchAssociationStore for AppState {
    type Error = String;

    fn has_global_model_reader(&self) -> bool {
        self.data.has_global_model_reader()
    }

    fn has_global_model_writer(&self) -> bool {
        self.data.has_global_model_writer()
    }

    fn model_fetch_internal_error(&self, message: String) -> Self::Error {
        message
    }

    async fn list_admin_provider_models(
        &self,
        query: &AdminProviderModelListQuery,
    ) -> Result<Vec<StoredAdminProviderModel>, Self::Error> {
        AppState::list_admin_provider_models(self, query)
            .await
            .map_err(|err| format!("{err:?}"))
    }

    async fn list_admin_global_models(
        &self,
        query: &AdminGlobalModelListQuery,
    ) -> Result<StoredAdminGlobalModelPage, Self::Error> {
        AppState::list_admin_global_models(self, query)
            .await
            .map_err(|err| format!("{err:?}"))
    }

    async fn create_admin_provider_model(
        &self,
        record: &UpsertAdminProviderModelRecord,
    ) -> Result<Option<StoredAdminProviderModel>, Self::Error> {
        AppState::create_admin_provider_model(self, record)
            .await
            .map_err(|err| format!("{err:?}"))
    }

    async fn list_provider_catalog_keys_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, Self::Error> {
        AppState::list_provider_catalog_keys_by_provider_ids(self, provider_ids)
            .await
            .map_err(|err| format!("{err:?}"))
    }
}

#[async_trait]
impl RequestCandidateRuntimeReader for AppState {
    async fn read_request_candidates_by_request_id(
        &self,
        request_id: &str,
    ) -> Result<Vec<StoredRequestCandidate>, aether_contracts::ContractError> {
        AppState::read_request_candidates_by_request_id(self, request_id)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}

#[async_trait]
impl RequestCandidateRuntimeCapabilityReader for AppState {
    async fn read_request_candidate_user_model_capability_settings(
        &self,
        user_id: &str,
    ) -> Result<Option<Value>, aether_contracts::ContractError> {
        AppState::read_user_model_capability_settings(self, user_id)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn read_request_candidate_api_key_force_capabilities(
        &self,
        user_id: &str,
        api_key_id: &str,
    ) -> Result<Option<Value>, aether_contracts::ContractError> {
        AppState::read_auth_api_key_force_capabilities(self, user_id, api_key_id)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}

#[async_trait]
impl RequestCandidateRuntimeWriter for AppState {
    fn has_request_candidate_data_writer(&self) -> bool {
        AppState::has_request_candidate_data_writer(self)
    }

    async fn upsert_request_candidate(
        &self,
        candidate: UpsertRequestCandidateRecord,
    ) -> Result<Option<StoredRequestCandidate>, aether_contracts::ContractError> {
        AppState::upsert_request_candidate(self, candidate)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn enqueue_request_candidate_status(
        &self,
        candidate: UpsertRequestCandidateRecord,
    ) -> Result<Option<()>, aether_contracts::ContractError> {
        AppState::enqueue_request_candidate_status(self, candidate)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    fn try_enqueue_request_candidate_status(
        &self,
        candidate: UpsertRequestCandidateRecord,
    ) -> Result<(), Box<UpsertRequestCandidateRecord>> {
        AppState::try_enqueue_request_candidate_status(self, candidate)
    }
}

#[async_trait]
impl SchedulerRuntimeState for AppState {
    async fn read_provider_quota_snapshot(
        &self,
        provider_id: &str,
    ) -> Result<Option<StoredProviderQuotaSnapshot>, aether_contracts::ContractError> {
        AppState::read_provider_quota_snapshot(self, provider_id)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn read_provider_catalog_providers_by_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogProvider>, aether_contracts::ContractError> {
        AppState::read_provider_catalog_providers_by_ids(self, provider_ids)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn read_provider_catalog_keys_by_ids(
        &self,
        key_ids: &[String],
    ) -> Result<Vec<StoredProviderCatalogKey>, aether_contracts::ContractError> {
        AppState::read_provider_catalog_keys_by_ids(self, key_ids)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn read_recent_request_candidates(
        &self,
        limit: usize,
    ) -> Result<Vec<StoredRequestCandidate>, aether_contracts::ContractError> {
        AppState::read_recent_runtime_request_candidates(self, limit)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    fn provider_key_rpm_reset_at(&self, key_id: &str, now_unix_secs: u64) -> Option<u64> {
        AppState::provider_key_rpm_reset_at(self, key_id, now_unix_secs)
    }

    fn read_cached_scheduler_affinity_target(
        &self,
        cache_key: &str,
        ttl: Duration,
    ) -> Option<SchedulerAffinityTarget> {
        AppState::read_scheduler_affinity_target(self, cache_key, ttl)
    }
}

impl aether_contracts::SystemConfigJsonReader for AppState {
    fn read_system_config_json_value<'a>(
        &'a self,
        key: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Option<serde_json::Value>, aether_contracts::ContractError>,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            AppState::read_system_config_json_value(self, key)
                .await
                .map_err(GatewayError::into_contract_error)
        })
    }
}

impl aether_gateway_data::RateLimitRuntimeSource for AppState {
    fn rate_limit_runtime_state(&self) -> &aether_runtime_state::RuntimeState {
        self.runtime_state.as_ref()
    }
}

#[async_trait]
impl aether_gateway_maintenance_core::host::MaintenanceHost for AppState {
    fn runtime_state(&self) -> &aether_runtime_state::RuntimeState {
        self.runtime_state.as_ref()
    }

    fn catalog_readable(&self) -> bool {
        self.data.has_provider_catalog_reader()
    }

    fn catalog_writable(&self) -> bool {
        self.data.has_provider_catalog_writer()
    }

    fn pool_scores_readable(&self) -> bool {
        self.data.has_pool_score_reader()
    }

    fn pool_scores_writable(&self) -> bool {
        self.data.has_pool_score_writer()
    }

    async fn system_config_bool(
        &self,
        key: &str,
        default: bool,
    ) -> Result<bool, aether_contracts::ContractError> {
        aether_gateway_maintenance_core::system_config_bool(&self.data, key, default)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn catalog_providers(
        &self,
        active_only: bool,
    ) -> Result<
        Vec<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogProvider>,
        aether_contracts::ContractError,
    > {
        self.data
            .list_provider_catalog_providers(active_only)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn catalog_key_summaries(
        &self,
        provider_ids: &[String],
    ) -> Result<
        Vec<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKeyMaintenanceSummary>,
        aether_contracts::ContractError,
    >{
        self.data
            .list_provider_catalog_key_maintenance_summaries_by_provider_ids(provider_ids)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn catalog_keys_by_ids(
        &self,
        key_ids: &[String],
    ) -> Result<
        Vec<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey>,
        aether_contracts::ContractError,
    > {
        self.data
            .list_provider_catalog_keys_by_ids(key_ids)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn catalog_keys_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<
        Vec<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey>,
        aether_contracts::ContractError,
    > {
        self.data
            .list_provider_catalog_keys_by_provider_ids(provider_ids)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn catalog_endpoints_by_provider_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<
        Vec<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint>,
        aether_contracts::ContractError,
    > {
        self.data
            .list_provider_catalog_endpoints_by_provider_ids(provider_ids)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn read_provider_catalog_providers_by_ids(
        &self,
        provider_ids: &[String],
    ) -> Result<
        Vec<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogProvider>,
        aether_contracts::ContractError,
    > {
        AppState::read_provider_catalog_providers_by_ids(self, provider_ids)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn read_provider_catalog_endpoints_by_ids(
        &self,
        endpoint_ids: &[String],
    ) -> Result<
        Vec<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint>,
        aether_contracts::ContractError,
    > {
        AppState::read_provider_catalog_endpoints_by_ids(self, endpoint_ids)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn read_provider_transport_snapshot(
        &self,
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
    ) -> Result<
        Option<aether_provider_transport::GatewayProviderTransportSnapshot>,
        aether_contracts::ContractError,
    > {
        AppState::read_provider_transport_snapshot(self, provider_id, endpoint_id, key_id)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn pool_member_scores(
        &self,
        query: &aether_data_contracts::repository::pool_scores::GetPoolMemberScoresByIdsQuery,
    ) -> Result<
        Vec<aether_data_contracts::repository::pool_scores::StoredPoolMemberScore>,
        aether_contracts::ContractError,
    > {
        self.data
            .get_pool_member_scores_by_ids(query)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn upsert_pool_member_score(
        &self,
        row: aether_data_contracts::repository::pool_scores::UpsertPoolMemberScore,
    ) -> Result<
        Option<aether_data_contracts::repository::pool_scores::StoredPoolMemberScore>,
        aether_contracts::ContractError,
    > {
        self.data
            .upsert_pool_member_score(row)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    fn foreground_requests_in_flight(&self) -> usize {
        self.request_concurrency_snapshot()
            .map(|snapshot| snapshot.in_flight)
            .unwrap_or(0)
    }

    async fn pool_member_scores_page(
        &self,
        query: &aether_data_contracts::repository::pool_scores::ListPoolMemberScoresQuery,
    ) -> Result<
        Vec<aether_data_contracts::repository::pool_scores::StoredPoolMemberScore>,
        aether_contracts::ContractError,
    > {
        self.data
            .list_pool_member_scores(query)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn mark_pool_member_probe_in_progress(
        &self,
        attempt: aether_data_contracts::repository::pool_scores::PoolMemberProbeAttempt,
    ) -> Result<usize, aether_contracts::ContractError> {
        self.data
            .mark_pool_member_probe_in_progress(attempt)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn record_pool_member_probe_result(
        &self,
        result: aether_data_contracts::repository::pool_scores::PoolMemberProbeResult,
    ) -> Result<usize, aether_contracts::ContractError> {
        self.data
            .record_pool_member_probe_result(result)
            .await
            .map_err(|err| aether_contracts::ContractError::Internal(err.to_string()))
    }

    async fn force_local_oauth_refresh_entry(
        &self,
        transport: &aether_provider_transport::GatewayProviderTransportSnapshot,
    ) -> Result<
        Option<aether_provider_transport::CachedOAuthEntry>,
        aether_provider_transport::LocalOAuthRefreshError,
    > {
        AppState::force_local_oauth_refresh_entry(self, transport).await
    }

    async fn resolve_local_oauth_request_auth(
        &self,
        transport: &aether_provider_transport::GatewayProviderTransportSnapshot,
    ) -> Result<
        Option<aether_provider_transport::LocalResolvedOAuthRequestAuth>,
        aether_contracts::ContractError,
    > {
        AppState::resolve_local_oauth_request_auth(self, transport)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}
