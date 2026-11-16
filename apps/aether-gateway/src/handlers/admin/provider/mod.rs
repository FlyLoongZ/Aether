//! The provider admin family: a thin shim over `aether-admin-provider`.
//!
//! Wave 1 moved `shared/`, `crud/` and `models/` (~2,377 lines) into
//! [`aether_admin_provider`]; wave 2 added `query/`, `summary/` and `pool/`
//! (~6,800 lines); wave 3 added `pool_admin/` and `ops/` (~8,400 lines); wave 4a
//! added `write/` and `strategy/` (~3,900 lines); wave 4b/4c added `oauth/` and
//! `oauth_quota/` (~19.8k); wave 5 added `endpoint_keys/`, `endpoints_admin/` and
//! `delete_task.rs` (2,892 lines). What is left here is the part that has to know
//! about this process:
//!
//! * `impl ProviderHost for AppState` — the single place that says "this process
//!   is the provider host", with [`GatewayError::into_contract_error`] at every
//!   method so a `Client { status }` survives the boundary;
//! * the re-exports in `shared/`, `crud/`, `models/`, `query/`, `summary/`,
//!   `pool/`, `pool_admin/`, `ops/`, `write/` and `strategy/`, so every import
//!   site above kept its spelling;
//! * the two shims wave 5 left behind — `endpoint_keys.rs` and
//!   `endpoints_admin/` — which exist only so `handlers/admin/endpoint/routes.rs`
//!   and `handlers/admin/request/system/import.rs` kept their spelling;
//! * `delete_task.rs`, now a two-function shim plus the one test that needs
//!   `AppState::new()`;
//! * the family's one dispatcher, re-exported from
//!   `aether_admin_provider::request::routes` since wave 6 moved it there.
//!
//! Wave 6 moved the last piece — `handlers/admin/request/provider/**` and
//! `provider/routes.rs` — into [`aether_admin_provider::request`]. Four groups of
//! `AppState` methods stayed in the app anyway, because nine modules wave 6 may
//! not edit name them; `request/provider/mod.rs` lists them by caller and
//! `request/provider/transport.rs` is one of the two files left standing.
//!
//! The one temporary method wave 4a left — `rotate_codex_credential_generation`,
//! whose body is `oauth_quota::provisioning::rotate_codex_credential_generation` —
//! can no longer be deleted: its two callers are `write/keys/{create,update}.rs`,
//! which wave 6 may not edit. It is a forwarder into the crate, like the four
//! wave-5 ones below.
//!
//! Wave 3 left two things behind on purpose, and both are visible below:
//!
//! * the four pool batch *bodies* (`build_admin_pool_batch_{import,action,update}_response`
//!   and `build_admin_pool_cleanup_banned_keys_response`), whose bodies are now
//!   `aether_admin_provider::request::tasks` and whose callers are
//!   `pool_admin::batch_routes` (wave 3 code, not editable by wave 6);
//! * the two Provider Ops credential-migration tests in
//!   [`ops`](self::ops), which need `AppState::new()` and the testkit's in-memory
//!   provider-catalog repository.
//!
//! # The shape of the boundary
//!
//! The crate's handlers take `&AdminAppState<'_, H>` with `H: ProviderHost`, and
//! `AdminAppState` derefs to `H`, so `state.<trait method>()` resolves through
//! the deref. The app pins `H = AppState` through `admin_api::AdminAppState`, so
//! the non-editable call sites in `handlers/admin/routes.rs` keep compiling
//! unchanged: the crate returns [`ContractError`] and the app has
//! `impl From<ContractError> for GatewayError`, so their `?` converts once.
//!
//! Most methods below are a delegation to an existing inherent `AppState` method.
//! The exceptions are the ones whose body lives in this file because it is
//! process-specific: `execute_provider_oauth_http_request` (the app's
//! `GatewayOAuthHttpExecutor`), `provider_oauth_token_url` (the `#[cfg(test)]`
//! override table), `record_provider_oauth_ephemeral_for_tests` (the same gate),
//! `attach_admin_audit_response`, `get/put/submit_provider_delete_task`,
//! `provider_ops_secret_key_ring`, `local_instance_id`, `redact_error_debug` and
//! the two `reconcile_*` pass-throughs.
//!
//! The fully-qualified `AppState::x(self, …)` form is deliberate: `AppState` has
//! inherent methods with several of these names, and the fully-qualified form
//! cannot be mistaken for the trait's.
//!
//! Wave 4b appended 15 more methods at the end of the block: the provider-OAuth
//! dispatch surface (`oauth/`), which needs the `#[cfg(test)]` token-URL override
//! table, the process's OAuth executor, the two ephemeral OAuth stores, the batch
//! workers' task payloads, the three Kiro IDC device calls, the operation proxy,
//! and the process name plus the log redactor.
//!
//! Wave 6 appended six: the four key-state writes and the batch write the request
//! side owns, the plural model fetch, and the test echo. See the crate's `host`
//! module for why each of them cannot be a `data()` call.

pub(crate) mod endpoints_admin;
pub(crate) mod oauth;
pub(crate) mod ops;
pub(crate) mod pool;
pub(crate) mod pool_admin;
pub(crate) mod shared;
pub(crate) mod write;

pub(crate) mod crud;
// One `impl ProviderHost for AppState` per provider wave; see the files.
pub(crate) mod delete_task;
mod models;

pub(crate) mod query;
pub(crate) mod strategy;

pub(super) use aether_admin_provider::request::routes::maybe_build_local_admin_provider_response;

use std::future::Future;

use aether_admin_provider::endpoints_admin::payloads::{
    AdminProviderEndpointCreateRequest, AdminProviderEndpointUpdatePatch,
};
use aether_admin_provider::host::{AdminProviderDeleteTask, ProviderHost};
use aether_admin_provider::oauth::session::{
    ProviderOAuthHttpResponse, StoredAdminProviderOAuthDeviceSession, StoredAdminProviderOAuthState,
};
use aether_admin_provider::oauth_quota::ProviderOAuthCredentialFence;
use aether_admin_provider::shared::payloads::{
    AdminImportProviderModelsRequest, AdminProviderCreateRequest,
    AdminProviderKeyBatchUpdateRequest, AdminProviderModelCreateRequest,
    AdminProviderModelUpdatePatch, AdminProviderUpdatePatch,
};
use aether_admin_values::provider::pool::{
    AdminPoolBatchActionRequest, AdminPoolBatchImportRequest,
};
use aether_contracts::{ContractError, ExecutionPlan, ExecutionResult, ProxySnapshot};
use aether_data_contracts::repository::candidates::{
    StoredRequestCandidate, UpsertRequestCandidateRecord,
};
use aether_data_contracts::repository::global_models::{
    StoredAdminProviderModel, UpsertAdminProviderModelRecord,
};
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveStateUpdate, ProviderCatalogKeyAdminCasUpdate,
    ProviderCatalogKeyHealthStateUpdate, ProviderCatalogKeyListQuery,
    ProviderCatalogKeyOAuthCredentialCasDelete, ProviderCatalogKeyOAuthRuntimeStateCasUpdate,
    ProviderCatalogKeyRuntimeMetadataUpdate, ProviderCatalogKeyStatusSnapshotUpdate,
    ProviderCatalogProviderConfigCasUpdate, StoredProviderCatalogEndpoint,
    StoredProviderCatalogKey, StoredProviderCatalogKeyPage, StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::quota::StoredProviderQuotaSnapshot;
use aether_model_fetch::{CodexManagementCatalog, ModelFetchRunSummary, ModelsFetchOutcome};
use aether_provider_transport::{
    CachedOAuthEntry, GatewayProviderTransportSnapshot, LocalOAuthRefreshError,
    LocalResolvedOAuthRequestAuth,
};
use aether_runtime_state::RuntimeLockLease;
use aether_system_config::SecretKeyRing;
use aether_usage_runtime::GatewaySyncReportRequest;
use axum::body::Body;
use axum::response::Response;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

use aether_admin_provider::host::ProviderOAuthEphemeralStore;
use aether_contracts::EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER;

use crate::admin_api::AdminAppState;
use crate::ai_serving::{maybe_build_sync_finalize_outcome, GatewayControlDecision};
use crate::handlers::admin::provider::write::provider::{
    reconcile_admin_fixed_provider_template_endpoints,
    reconcile_admin_fixed_provider_template_endpoints_after_update,
};
use crate::{AppState, GatewayError, LocalProviderDeleteTaskState};

/// `AppState` is the provider host.
///
/// Errors are narrowed once, here, with [`GatewayError::into_contract_error`], so
/// a `Client { status }` the app produced never comes back as a `500`. The four
/// methods that reach a *free* function rather than an inherent method do so
/// because that is where the body lives:
///
/// * the two `reconcile_*` (wave 4a) call the crate's `write::provider`, so there
///   is nothing left to narrow — their `impl` bodies are bare `.await`s;
/// * `submit_provider_delete_task` (wave 1) and
///   `rotate_codex_credential_generation` (wave 4a, temporary) call into
///   `task_runtime` and `oauth::provisioning` respectively.
///
/// Since wave 6 several methods with a `crate::`-rooted body are *forwarders into
/// this crate* rather than into an inherent `AppState` method:
/// `aether_admin_provider::request::{catalog,builders,tasks,oauth}` owns the body,
/// and the method is still on the trait only because a directory wave 6 may not
/// edit names it. Those bodies deliberately do **not** go through the app's
/// `impl`, so a host method here is the only copy.
///
/// Every one of them takes this process's `AdminAppState<'_>`, which is what the
/// crate's generic `H` parameter collapses to.
impl ProviderHost for AppState {
    // --- catalog reads and writes that are not data-lane calls -------------

    fn read_provider_catalog_providers_by_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_catalog_providers_by_ids(self, provider_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_provider_catalog_keys_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_provider_catalog_keys_by_provider_ids(self, provider_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn create_provider_catalog_provider<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        shift_existing_priorities_from: Option<i32>,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::create_provider_catalog_provider(
                self,
                provider,
                shift_existing_priorities_from,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn create_provider_catalog_provider_in_routing_group<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        shift_existing_priorities_from: Option<i32>,
        routing_group_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::create_provider_catalog_provider_in_routing_group(
                self,
                provider,
                shift_existing_priorities_from,
                routing_group_id,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_provider<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::update_provider_catalog_provider(self, provider)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- provider models ---------------------------------------------------

    fn admin_provider_model_name_exists<'a>(
        &'a self,
        provider_id: &'a str,
        provider_model_name: &'a str,
        exclude_model_id: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::admin_provider_model_name_exists(
                self,
                provider_id,
                provider_model_name,
                exclude_model_id,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn build_admin_provider_model_create_record<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminProviderModelCreateRequest,
    ) -> impl Future<Output = Result<UpsertAdminProviderModelRecord, String>> + Send + 'a {
        // The `Err` is a user-facing validation detail, not a transport
        // classification: it is passed through untouched so the crate renders
        // the same `400` body the app always did.
        async move {
            AppState::build_admin_provider_model_create_record(self, provider_id, payload).await
        }
    }

    fn build_admin_provider_model_update_record<'a>(
        &'a self,
        existing: &'a StoredAdminProviderModel,
        patch: AdminProviderModelUpdatePatch,
    ) -> impl Future<Output = Result<UpsertAdminProviderModelRecord, String>> + Send + 'a {
        async move { AppState::build_admin_provider_model_update_record(self, existing, patch).await }
    }

    fn create_admin_provider_model<'a>(
        &'a self,
        record: &'a UpsertAdminProviderModelRecord,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderModel>, ContractError>> + Send + 'a
    {
        async move {
            AppState::create_admin_provider_model(self, record)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_admin_provider_model<'a>(
        &'a self,
        record: &'a UpsertAdminProviderModelRecord,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderModel>, ContractError>> + Send + 'a
    {
        async move {
            AppState::update_admin_provider_model(self, record)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn delete_admin_provider_model<'a>(
        &'a self,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::delete_admin_provider_model(self, provider_id, model_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn build_admin_batch_assign_global_models_payload<'a>(
        &'a self,
        provider_id: &'a str,
        global_model_ids: Vec<String>,
    ) -> impl Future<Output = Result<Value, String>> + Send + 'a {
        async move {
            AppState::build_admin_batch_assign_global_models_payload(
                self,
                provider_id,
                global_model_ids,
            )
            .await
        }
    }

    fn build_admin_import_provider_models_payload<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminImportProviderModelsRequest,
    ) -> impl Future<Output = Result<Value, String>> + Send + 'a {
        async move {
            AppState::build_admin_import_provider_models_payload(self, provider_id, payload).await
        }
    }

    fn build_admin_provider_available_source_models_payload<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Option<Value>> + Send + 'a {
        async move {
            AppState::build_admin_provider_available_source_models_payload(self, provider_id).await
        }
    }

    // --- provider views and writes owned by later waves --------------------

    fn build_admin_provider_mapping_preview_payload<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Option<Value>> + Send + 'a {
        // Wave 5 moved the body; wave 6 deleted the one-line `AppState` forward
        // that used to sit in `request/provider/builders.rs`.
        async move {
            aether_admin_provider::delete_task::build_admin_provider_mapping_preview_payload(
                &AdminAppState::new(self),
                provider_id,
            )
            .await
        }
    }

    fn build_admin_create_provider_record<'a>(
        &'a self,
        payload: AdminProviderCreateRequest,
    ) -> impl Future<Output = Result<(StoredProviderCatalogProvider, Option<i32>), String>> + Send + 'a
    {
        async move {
            aether_admin_provider::write::provider::build_admin_create_provider_record(
                &AdminAppState::new(self),
                payload,
            )
            .await
        }
    }

    fn build_admin_update_provider_record<'a>(
        &'a self,
        existing: &'a StoredProviderCatalogProvider,
        patch: AdminProviderUpdatePatch,
    ) -> impl Future<Output = Result<StoredProviderCatalogProvider, String>> + Send + 'a {
        async move {
            aether_admin_provider::write::provider::build_admin_update_provider_record(
                &AdminAppState::new(self),
                existing,
                patch,
            )
            .await
        }
    }

    fn reconcile_admin_fixed_provider_template_endpoints<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a {
        // Wave 4a moved the body into the crate, so there is nothing left to
        // narrow here: the call already returns `ContractError`.
        async move {
            reconcile_admin_fixed_provider_template_endpoints(&AdminAppState::new(self), provider)
                .await
        }
    }

    fn reconcile_admin_fixed_provider_template_endpoints_after_update<'a>(
        &'a self,
        previous_provider: &'a StoredProviderCatalogProvider,
        updated_provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a {
        async move {
            reconcile_admin_fixed_provider_template_endpoints_after_update(
                &AdminAppState::new(self),
                previous_provider,
                updated_provider,
            )
            .await
        }
    }

    // --- wave 4a: the two endpoint writes, and one temporary capability ----

    fn create_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint: &'a StoredProviderCatalogEndpoint,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a
    {
        async move {
            AppState::create_provider_catalog_endpoint(self, endpoint)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint: &'a StoredProviderCatalogEndpoint,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a
    {
        async move {
            AppState::update_provider_catalog_endpoint(self, endpoint)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    // --- catalogue rows whose reads rewrite or decrypt ---------------------

    fn list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_provider_catalog_providers(self, active_only)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_provider_catalog_endpoints_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_provider_catalog_endpoints_by_provider_ids(self, provider_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn read_provider_quota_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProviderQuotaSnapshot>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_quota_snapshot(self, provider_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn parse_catalog_auth_config_json(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Option<serde_json::Map<String, Value>> {
        crate::handlers::shared::parse_catalog_auth_config_json(self, key)
    }

    // --- the request path, as the provider-query probe uses it -------------

    fn read_provider_transport_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_transport_snapshot(self, provider_id, endpoint_id, key_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn resolve_transport_proxy_snapshot<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a {
        // No `map_err`: the app's resolver already collapsed "no proxy" and
        // "proxy node unavailable" into `None`/an unavailable snapshot.
        async move { AppState::resolve_transport_proxy_snapshot(self, transport).await }
    }

    fn resolve_local_oauth_request_auth<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<LocalResolvedOAuthRequestAuth>, ContractError>> + Send + 'a
    {
        async move {
            AppState::resolve_local_oauth_request_auth(self, transport)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn hydrate_antigravity_project_metadata_for_transport<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<GatewayProviderTransportSnapshot>> + Send + 'a {
        async move {
            AppState::hydrate_antigravity_project_metadata_for_transport(self, transport).await
        }
    }

    fn execute_execution_runtime_sync_plan<'a>(
        &'a self,
        trace_id: Option<&'a str>,
        plan: &'a ExecutionPlan,
    ) -> impl Future<Output = Result<ExecutionResult, ContractError>> + Send + 'a {
        async move {
            AppState::execute_execution_runtime_sync_plan(self, trace_id, plan)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn fetch_models_from_transports_for_management<'a>(
        &'a self,
        transports: &'a [GatewayProviderTransportSnapshot],
        codex_client_version: Option<&'a str>,
    ) -> impl Future<Output = Result<ModelsFetchOutcome, String>> + Send + 'a {
        async move {
            // `AppState` is the process's `ModelFetchTransportRuntime`; the
            // crate gets one call, not the three capabilities behind it.
            aether_model_fetch::fetch_models_from_transports_for_management(
                self,
                transports,
                codex_client_version,
            )
            .await
        }
    }

    fn read_codex_management_catalog<'a>(
        &'a self,
        provider_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Option<CodexManagementCatalog>> + Send + 'a {
        async move { crate::model_fetch::read_codex_management_catalog(self, provider_id, key_id).await }
    }

    fn store_codex_management_catalog<'a>(
        &'a self,
        catalog: &'a CodexManagementCatalog,
        transports: &'a [GatewayProviderTransportSnapshot],
        models: Vec<Value>,
        etag: Option<&'a str>,
    ) -> impl Future<Output = ()> + Send + 'a {
        async move {
            crate::model_fetch::store_codex_management_catalog(
                self, catalog, transports, models, etag,
            )
            .await
        }
    }

    fn write_upstream_models_cache<'a>(
        &'a self,
        provider_id: &'a str,
        key_id: &'a str,
        models: &'a [Value],
    ) -> impl Future<Output = ()> + Send + 'a {
        async move {
            <AppState as aether_model_fetch::ModelFetchRuntimeState>::write_upstream_models_cache(
                self,
                provider_id,
                key_id,
                models,
            )
            .await
        }
    }

    fn upsert_provider_catalog_key_upstream_metadata_namespace<'a>(
        &'a self,
        key_id: &'a str,
        namespace: &'a str,
        value: &'a Value,
        updated_at: Option<u64>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::upsert_provider_catalog_key_upstream_metadata_namespace(
                self, key_id, namespace, value, updated_at,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn upsert_request_candidate<'a>(
        &'a self,
        record: UpsertRequestCandidateRecord,
    ) -> impl Future<Output = Result<Option<StoredRequestCandidate>, ContractError>> + Send + 'a
    {
        async move {
            AppState::upsert_request_candidate(self, record)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn finalize_local_sync_report_body<'a>(
        &'a self,
        route_path: &'a str,
        trace_id: &'a str,
        provider_api_format: &'a str,
        report: &'a GatewaySyncReportRequest,
    ) -> impl Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a {
        async move {
            // The synthetic decision is the app's: `GatewayControlDecision` is
            // request-lifecycle vocabulary. Everything else is already in
            // `report`, which the crate built.
            let decision = GatewayControlDecision::synthetic(
                route_path,
                Some("admin_proxy".to_string()),
                Some("provider_query_manage".to_string()),
                Some("test_model_failover".to_string()),
                Some(provider_api_format.to_string()),
            );
            let outcome = maybe_build_sync_finalize_outcome(
                crate::execution_runtime::ResponseHeaderContext::none(),
                trace_id,
                &decision,
                report,
            )
            .await
            .map_err(GatewayError::into_contract_error)?;
            let Some(outcome) = outcome else {
                return Ok(None);
            };
            let bytes = axum::body::to_bytes(
                outcome.response.into_body(),
                crate::headers::max_internal_buffered_body_bytes(),
            )
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()).into_contract_error())?;
            serde_json::from_slice::<Value>(&bytes)
                .map(Some)
                .map_err(|err| GatewayError::Internal(err.to_string()).into_contract_error())
        }
    }

    // --- process memory ----------------------------------------------------

    fn get_provider_delete_task(&self, task_id: &str) -> Option<AdminProviderDeleteTask> {
        // Field-for-field: the crate renders the payload and reads `status` for
        // the terminal-state audit decision, so `status` crosses as the app's
        // string vocabulary rather than as a parsed enum.
        AppState::get_provider_delete_task(self, task_id).map(|task| AdminProviderDeleteTask {
            task_id: task.task_id,
            provider_id: task.provider_id,
            status: task.status,
            stage: task.stage,
            total_keys: task.total_keys,
            deleted_keys: task.deleted_keys,
            total_endpoints: task.total_endpoints,
            deleted_endpoints: task.deleted_endpoints,
            message: task.message,
        })
    }

    fn submit_provider_delete_task<'a>(
        &'a self,
        provider_id: &'a str,
        created_by: Option<&'a str>,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a {
        async move {
            // The queue, the task reservation and the spawn all live in
            // `task_runtime`; the crate asks for "queue one of these", not for
            // the three steps.
            crate::task_runtime::submit_provider_delete_task(
                &AdminAppState::new(self),
                provider_id,
                created_by,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    // --- audit attach ------------------------------------------------------

    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body> {
        crate::handlers::shared::attach_admin_audit_response(
            response,
            event_name,
            action,
            target_type,
            target_id,
        )
    }

    // --- wave 3: catalogue rows whose reads decrypt, and one write ---------

    fn list_provider_catalog_key_page<'a>(
        &'a self,
        query: &'a ProviderCatalogKeyListQuery,
    ) -> impl Future<Output = Result<StoredProviderCatalogKeyPage, ContractError>> + Send + 'a {
        async move {
            AppState::list_provider_catalog_key_page(self, query)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn read_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_catalog_keys_by_ids(self, key_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn compare_and_swap_provider_catalog_provider_config<'a>(
        &'a self,
        update: &'a ProviderCatalogProviderConfigCasUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::compare_and_swap_provider_catalog_provider_config(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn resolve_admin_connector_proxy_snapshot<'a>(
        &'a self,
        connector_config: Option<&'a Map<String, Value>>,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a {
        // No `map_err`: the resolver already answers `None` for "no proxy" and
        // an unavailable snapshot for "node configured but unreachable", which
        // is what both the console and the request path render.
        async move { AppState::resolve_admin_connector_proxy_snapshot(self, connector_config).await }
    }

    fn provider_ops_secret_key_ring(&self) -> &dyn SecretKeyRing {
        // `impl SecretKeyRing for AppState` is in `handlers/shared/mod.rs`; the
        // ring is the same one every sealed envelope in this process uses.
        self
    }

    // --- wave 3: the pool batch mutations whose bodies are wave 5's --------

    fn build_admin_pool_batch_import_response<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminPoolBatchImportRequest,
    ) -> impl Future<Output = Result<Response<Body>, ContractError>> + Send + 'a {
        // The body is `aether_admin_provider::request::tasks` since wave 6; the
        // method stays because `pool_admin::batch_routes` names it.
        async move {
            aether_admin_provider::request::tasks::build_admin_pool_batch_import_response(
                &AdminAppState::new(self),
                provider_id,
                payload,
            )
            .await
        }
    }

    fn build_admin_pool_batch_action_response<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminPoolBatchActionRequest,
    ) -> impl Future<Output = Result<Response<Body>, ContractError>> + Send + 'a {
        async move {
            aether_admin_provider::request::tasks::build_admin_pool_batch_action_response(
                &AdminAppState::new(self),
                provider_id,
                payload,
            )
            .await
        }
    }

    fn build_admin_pool_batch_update_response<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminProviderKeyBatchUpdateRequest,
    ) -> impl Future<Output = Result<Response<Body>, ContractError>> + Send + 'a {
        async move {
            aether_admin_provider::request::tasks::build_admin_pool_batch_update_response(
                &AdminAppState::new(self),
                provider_id,
                payload,
            )
            .await
        }
    }

    fn build_admin_pool_cleanup_banned_keys_response<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<Response<Body>, ContractError>> + Send + 'a {
        async move {
            aether_admin_provider::request::tasks::build_admin_pool_cleanup_banned_keys_response(
                &AdminAppState::new(self),
                provider_id,
            )
            .await
        }
    }

    // ---------------------------------------------------------------------
    // Wave 4b: the provider-OAuth dispatch surface
    //
    // The OAuth flows themselves — the `#[cfg(test)]` URL override table, the
    // process's OAuth executor, the two ephemeral stores, the batch workers' task
    // payloads, the three Kiro IDC device calls, the operation proxy, the
    // post-write account refresh, and the two process-wide one-liners. The 20
    // catalogue/refresh-cache capabilities `oauth_quota` also needs live in
    // `oauth_quota_host.rs`'s staging file and merge into this same block; the
    // two sets are disjoint.
    //
    // Four methods answer `Err(Response<Body>)` rather than a `ContractError`
    // (the device-session store and the three Kiro OIDC calls): the status was
    // already decided between `400`, `503` and `409` and the `{"detail": …}` body
    // already built, and re-deriving it here would be a second opinion about what
    // the console shows. Since wave 6 the *body* of those four is
    // `aether_admin_provider::request::oauth` and it returns the rendered response
    // directly, so there is no `ApiError` conversion left anywhere in this file.
    // ---------------------------------------------------------------------

    fn provider_oauth_token_url(&self, provider_type: &str, default_token_url: &str) -> String {
        // The override table is `#[cfg(test)]`-only — the OAuth integration tests
        // point the Kiro, xAI and Antigravity flows at a loopback server — and the
        // gate has to stay in the app, which is why this is a host method at all.
        AppState::provider_oauth_token_url(self, provider_type, default_token_url)
    }

    fn execute_provider_oauth_http_request<'a>(
        &'a self,
        request_id: &'a str,
        method: axum::http::Method,
        url: &'a str,
        headers: &'a axum::http::HeaderMap,
        content_type: Option<&'a str>,
        json_body: Option<Value>,
        body_bytes: Option<Vec<u8>>,
        proxy: Option<ProxySnapshot>,
    ) -> impl Future<Output = Result<ProviderOAuthHttpResponse, String>> + Send + 'a {
        // The body moved here from `handlers/admin/request/provider/oauth.rs` in
        // wave 6: it builds this process's `GatewayOAuthHttpExecutor`, which a
        // crate cannot name. Everything else about it is the transport's.
        async move {
            let network = aether_oauth::network::OAuthNetworkContext::provider_operation(proxy);
            let request = aether_oauth::network::OAuthHttpRequest {
                request_id: request_id.to_string(),
                method,
                url: url.to_string(),
                headers: admin_provider_oauth_execution_headers(headers),
                content_type: content_type
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned),
                json_body,
                body_bytes,
                network,
                transport_profile: None,
            };
            let response = aether_oauth::network::OAuthHttpExecutor::execute(
                &crate::oauth::GatewayOAuthHttpExecutor::new(AdminAppState::new(self)),
                request,
            )
            .await
            .map_err(|err| err.to_string())?;
            Ok(ProviderOAuthHttpResponse {
                // The app floors an unparseable upstream status to `502`; the crate
                // keeps the resulting `StatusCode` rather than the raw `u16`, so that
                // floor is not re-derived per call site.
                status: axum::http::StatusCode::from_u16(response.status_code)
                    .unwrap_or(axum::http::StatusCode::BAD_GATEWAY),
                body_text: response.body_text,
                json_body: response.json_body,
            })
        }
    }

    fn save_provider_oauth_state<'a>(
        &'a self,
        key_id: &'a str,
        provider_id: &'a str,
        provider_type: &'a str,
        pkce_verifier: Option<&'a str>,
        expected_encrypted_auth_config: Option<&'a str>,
        initiated_by_user_id: &'a str,
        initiated_by_session_id: Option<&'a str>,
        initiated_by_management_token_id: Option<&'a str>,
    ) -> impl Future<Output = Result<String, ContractError>> + Send + 'a {
        // The body (nonce generation, validation, the sealed envelope and the TTL
        // write) is `aether_admin_provider::request::oauth` since wave 6. The
        // method stays because `oauth::dispatch` names it as a host capability.
        async move {
            aether_admin_provider::request::oauth::save_provider_oauth_state(
                &AdminAppState::new(self),
                key_id,
                provider_id,
                provider_type,
                pkce_verifier,
                expected_encrypted_auth_config,
                initiated_by_user_id,
                initiated_by_session_id,
                initiated_by_management_token_id,
            )
            .await
        }
    }

    fn load_provider_oauth_state<'a>(
        &'a self,
        nonce: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderOAuthState>, ContractError>> + Send + 'a
    {
        // The crate deserializes its own mirror of the record, so no conversion is
        // needed: the two are field-for-field and both carry the `serde` aliases.
        async move {
            aether_admin_provider::request::oauth::load_provider_oauth_state(
                &AdminAppState::new(self),
                nonce,
            )
            .await
        }
    }

    fn consume_provider_oauth_state<'a>(
        &'a self,
        nonce: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderOAuthState>, ContractError>> + Send + 'a
    {
        async move {
            aether_admin_provider::request::oauth::consume_provider_oauth_state(
                &AdminAppState::new(self),
                nonce,
            )
            .await
        }
    }

    fn save_provider_oauth_batch_task_payload<'a>(
        &'a self,
        task_id: &'a str,
        task_state: &'a Value,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a {
        async move {
            aether_admin_provider::request::oauth::save_provider_oauth_batch_task_payload(
                &AdminAppState::new(self),
                task_id,
                task_state,
            )
            .await
        }
    }

    fn read_provider_oauth_batch_task_payload<'a>(
        &'a self,
        provider_id: &'a str,
        task_id: &'a str,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send + 'a {
        async move {
            aether_admin_provider::request::oauth::read_provider_oauth_batch_task_payload(
                &AdminAppState::new(self),
                provider_id,
                task_id,
            )
            .await
        }
    }

    fn save_provider_oauth_device_session<'a>(
        &'a self,
        session_id: &'a str,
        session: &'a StoredAdminProviderOAuthDeviceSession,
        ttl_seconds: u64,
    ) -> impl Future<Output = Result<(), Response<Body>>> + Send + 'a {
        async move {
            aether_admin_provider::request::oauth::save_provider_oauth_device_session(
                &AdminAppState::new(self),
                session_id,
                session,
                ttl_seconds,
            )
            .await
        }
    }

    fn read_provider_oauth_device_session<'a>(
        &'a self,
        session_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderOAuthDeviceSession>, ContractError>>
           + Send
           + 'a {
        async move {
            aether_admin_provider::request::oauth::read_provider_oauth_device_session(
                &AdminAppState::new(self),
                session_id,
            )
            .await
        }
    }

    fn register_admin_kiro_device_oidc_client<'a>(
        &'a self,
        region: &'a str,
        start_url: &'a str,
        proxy: Option<ProxySnapshot>,
    ) -> impl Future<Output = Result<Value, Response<Body>>> + Send + 'a {
        async move {
            aether_admin_provider::request::oauth::register_admin_kiro_device_oidc_client(
                &AdminAppState::new(self),
                region,
                start_url,
                proxy,
            )
            .await
        }
    }

    fn start_admin_kiro_device_authorization<'a>(
        &'a self,
        region: &'a str,
        client_id: &'a str,
        client_secret: &'a str,
        start_url: &'a str,
        proxy: Option<ProxySnapshot>,
    ) -> impl Future<Output = Result<Value, Response<Body>>> + Send + 'a {
        async move {
            aether_admin_provider::request::oauth::start_admin_kiro_device_authorization(
                &AdminAppState::new(self),
                region,
                client_id,
                client_secret,
                start_url,
                proxy,
            )
            .await
        }
    }

    fn poll_admin_kiro_device_token<'a>(
        &'a self,
        region: &'a str,
        client_id: &'a str,
        client_secret: &'a str,
        device_code: &'a str,
        proxy: Option<ProxySnapshot>,
    ) -> impl Future<Output = Result<Value, Response<Body>>> + Send + 'a {
        async move {
            aether_admin_provider::request::oauth::poll_admin_kiro_device_token(
                &AdminAppState::new(self),
                region,
                client_id,
                client_secret,
                device_code,
                proxy,
            )
            .await
        }
    }

    fn resolve_admin_provider_oauth_operation_proxy_snapshot<'a>(
        &'a self,
        temporary_proxy_node_id: Option<&'a str>,
        configured_proxies: &'a [Option<&'a Value>],
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a {
        // No `map_err`: "no proxy" and "the node is configured but unreachable"
        // are both answers here, and the resolver already encoded them.
        async move {
            crate::oauth::resolve_provider_oauth_operation_proxy_snapshot(
                self,
                temporary_proxy_node_id,
                configured_proxies,
            )
            .await
        }
    }

    fn local_instance_id(&self) -> &str {
        AppState::local_instance_id(self)
    }

    fn redact_error_debug(&self, error: &dyn std::fmt::Debug) -> String {
        // The app's redactor takes `Display`, so the `Debug` rendering is
        // formatted first — the same shape `AdminSystemHost` uses.
        crate::error::redact_error_detail(&format!("{error:?}"))
    }

    // --- wave 4c: OAuth quota and provisioning -----------------------------
    // ---------------------------------------------------------------------
    // 1. The transport snapshot a credential fence is read from
    // ---------------------------------------------------------------------

    fn read_provider_transport_snapshot_uncached<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a
    {
        // The cached read is what the request path wants; the quota probe wants
        // the opposite, because the whole point of its stabilization loop is to
        // see a credential that changed while it was deciding.
        async move {
            AppState::read_provider_transport_snapshot_uncached(
                self,
                provider_id,
                endpoint_id,
                key_id,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn resolve_transport_proxy_source<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<&'static str>> + Send + 'a {
        // The source vocabulary (`system` / node / configured) is the proxy
        // resolver's; the quota probe only logs it when a request fails, to say
        // which layer to look at.
        async move { AppState::resolve_transport_proxy_source(self, transport).await }
    }

    fn force_local_oauth_refresh_entry<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<CachedOAuthEntry>, LocalOAuthRefreshError>> + Send + 'a
    {
        // No `map_err`: the refresh error's variants are the classification the
        // quota code needs (an `HttpStatus` 401/403 becomes a stored invalidation
        // marker, everything else a generic message).
        async move { AppState::force_local_oauth_refresh_entry(self, transport).await }
    }

    fn capture_provider_transport_credential_fence<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<ProviderOAuthCredentialFence>, ContractError>> + Send + 'a
    {
        async move {
            AppState::capture_provider_transport_credential_fence(self, transport)
                .await
                .map(|fence| {
                    // The two types are the same two fields; the app's is
                    // `pub(crate)` in a module this wave may not edit, so the
                    // crate names its own mirror and this is the only place both
                    // are visible.
                    fence.map(|fence| ProviderOAuthCredentialFence {
                        encrypted_auth_config: fence.encrypted_auth_config,
                        credential: fence.credential,
                    })
                })
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn persist_local_oauth_refresh_failure_state<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
        status_code: u16,
        body_excerpt: &'a str,
        access_token_invalid_proven: bool,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::persist_local_oauth_refresh_failure_state(
                self,
                transport,
                status_code,
                body_excerpt,
                access_token_invalid_proven,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    // ---------------------------------------------------------------------
    // 2. Catalog key reads and writes that open or invalidate
    // ---------------------------------------------------------------------

    fn list_provider_catalog_keys_by_ids_strong<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        async move {
            AppState::list_provider_catalog_keys_by_ids_strong(self, key_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn create_provider_catalog_key<'a>(
        &'a self,
        key: &'a StoredProviderCatalogKey,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        async move {
            AppState::create_provider_catalog_key(self, key)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_key_oauth_runtime_state<'a>(
        &'a self,
        key_id: &'a str,
        oauth_invalid_at: Option<DateTime<Utc>>,
        oauth_invalid_reason: Option<&'a str>,
        updated_at: Option<DateTime<Utc>>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::update_provider_catalog_key_oauth_runtime_state(
                self,
                key_id,
                oauth_invalid_at,
                oauth_invalid_reason,
                updated_at,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_key_status_snapshot<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyStatusSnapshotUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::update_provider_catalog_key_status_snapshot(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_key_runtime_metadata<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyRuntimeMetadataUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::update_provider_catalog_key_runtime_metadata(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn compare_and_update_provider_catalog_key_admin_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyAdminCasUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::compare_and_update_provider_catalog_key_admin_state(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn compare_and_update_provider_catalog_key_oauth_runtime_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyOAuthRuntimeStateCasUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::compare_and_update_provider_catalog_key_oauth_runtime_state(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn compare_and_delete_provider_catalog_key_oauth_credential<'a>(
        &'a self,
        delete: &'a ProviderCatalogKeyOAuthCredentialCasDelete,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::compare_and_delete_provider_catalog_key_oauth_credential(self, delete)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn delete_provider_catalog_key<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::delete_provider_catalog_key(self, key_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn cleanup_deleted_provider_catalog_refs<'a>(
        &'a self,
        provider_id: &'a str,
        provider_deleted: bool,
        endpoint_ids: &'a [String],
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a {
        async move {
            AppState::cleanup_deleted_provider_catalog_refs(
                self,
                provider_id,
                provider_deleted,
                endpoint_ids,
                key_ids,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn reset_provider_catalog_key_recovery_state_fenced<'a>(
        &'a self,
        key_id: &'a str,
        expected_encrypted_auth_config: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        // The body — the four-attempt health CAS with the credential fence — is
        // `aether_admin_provider::request::catalog` since wave 6. The method stays
        // because `oauth_quota::provisioning` and `oauth::dispatch::complete` name
        // it.
        async move {
            aether_admin_provider::request::catalog::reset_provider_catalog_key_recovery_state_fenced(
                &AdminAppState::new(self),
                key_id,
                expected_encrypted_auth_config,
            )
            .await
        }
    }

    // ---------------------------------------------------------------------
    // 3. OAuth refresh cache and account locks
    // ---------------------------------------------------------------------

    fn invalidate_local_oauth_refresh_entry<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = bool> + Send + 'a {
        async move { AppState::invalidate_local_oauth_refresh_entry(self, key_id).await }
    }

    fn acquire_provider_oauth_account_locks<'a>(
        &'a self,
        provider_type: &'a str,
        provider_id: &'a str,
        auth_config: &'a Map<String, Value>,
        operation: &'a str,
    ) -> impl Future<
        Output = Result<
            Vec<RuntimeLockLease>,
            aether_admin_provider::oauth::duplicates::ProviderOAuthAccountLockError,
        >,
    > + Send
           + 'a {
        // Which provider families serialize their account writes, and how the
        // lock key is derived from the credential identity, is
        // `oauth::duplicates`'s — two copies of that derivation would let two
        // processes take two different locks for the same account, which is the
        // one failure the lock exists to prevent.
        //
        // The error type crosses as-is rather than as a `ContractError`: it
        // carries the `detail` sentence and status the OAuth routes render, and
        // re-classifying it here would be a second opinion about a lock
        // contention.
        async move {
            aether_admin_provider::oauth::duplicates::acquire_provider_oauth_account_locks(
                &AdminAppState::new(self),
                provider_type,
                provider_id,
                auth_config,
                operation,
            )
            .await
        }
    }

    fn find_duplicate_provider_oauth_key<'a>(
        &'a self,
        provider_id: &'a str,
        auth_config: &'a Map<String, Value>,
        exclude_key_id: Option<&'a str>,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, String>> + Send + 'a {
        // `Err` is the user-facing detail the OAuth routes render, so it crosses
        // verbatim. The call goes to the crate's own copy rather than to the
        // app's inherent forwarder: `oauth/duplicates.rs` moved in this wave, and
        // the inherent forwarder's `crate::admin_api` re-export is the parallel
        // half's to re-point.
        async move {
            aether_admin_provider::oauth::duplicates::find_duplicate_provider_oauth_key(
                &AdminAppState::new(self),
                provider_id,
                auth_config,
                exclude_key_id,
            )
            .await
        }
    }

    // ---------------------------------------------------------------------
    // 4. Fire-and-forget: one account refresh after a credential write
    // ---------------------------------------------------------------------

    fn spawn_provider_oauth_account_state_refresh_after_update(
        &self,
        provider: StoredProviderCatalogProvider,
        key_id: String,
        proxy_override: Option<ProxySnapshot>,
    ) {
        // The task owns a `clone` of the process, which only the app can make;
        // the crate reaches it through this method rather than calling the free
        // function, because that would need `H: Clone + Sized` on every caller of
        // `provision_provider_oauth_token_payload_for_provider`.
        crate::handlers::admin::provider::oauth::runtime::spawn_provider_oauth_account_state_refresh_after_update(
            self.clone(),
            provider,
            key_id,
            proxy_override,
        );
    }

    // ---------------------------------------------------------------------
    // 5. Wave 5: the endpoint keys, the endpoints, and the delete task
    //
    // Seven permanent capabilities and four temporary ones. The permanent ones are
    // every method whose body is "read and open an envelope" or "write and then
    // drop a cache"; the temporary ones have their bodies in
    // `handlers/admin/request/provider/{catalog,builders}.rs` and
    // `model_fetch/runtime.rs`, which wave 6 moves.
    // ---------------------------------------------------------------------

    fn read_provider_catalog_endpoints_by_ids<'a>(
        &'a self,
        endpoint_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_catalog_endpoints_by_ids(self, endpoint_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_key<'a>(
        &'a self,
        key: &'a StoredProviderCatalogKey,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        // Protect + write + nine routing caches + the pool-score member of a key
        // that just went inactive. The endpoint delete is the caller: it strips a
        // format out of every key that named the endpoint it is removing.
        async move {
            AppState::update_provider_catalog_key(self, key)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn delete_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::delete_provider_catalog_endpoint(self, endpoint_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn delete_provider_catalog_provider<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::delete_provider_catalog_provider(self, provider_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn clear_provider_catalog_key_oauth_invalid_marker<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        // Four writes and two caches, in the app's order: the marker, then the
        // transport runtime state, then the status snapshot and its OAuth cache. The
        // crate cannot see that ordering, and getting it wrong leaves an invalid
        // transport resolution behind an error path.
        async move {
            AppState::clear_provider_catalog_key_oauth_invalid_marker(self, key_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn put_provider_delete_task(&self, task: &AdminProviderDeleteTask) {
        // The crate's task mirror is field-for-field with the app's task state, and
        // the task map is what the polling route reads. Converting here rather than
        // in the runner keeps `LocalProviderDeleteTaskState` — which three app
        // modules outside this family also write — out of the crate.
        AppState::put_provider_delete_task(
            self,
            LocalProviderDeleteTaskState {
                task_id: task.task_id.clone(),
                provider_id: task.provider_id.clone(),
                status: task.status.clone(),
                stage: task.stage.clone(),
                total_keys: task.total_keys,
                deleted_keys: task.deleted_keys,
                total_endpoints: task.total_endpoints,
                deleted_endpoints: task.deleted_endpoints,
                message: task.message.clone(),
            },
        );
    }

    fn build_admin_keys_grouped_by_format_payload<'a>(
        &'a self,
    ) -> impl Future<Output = Option<Value>> + Send + 'a {
        // The body is `handlers/public/system_modules_helpers/keys_grouped.rs`, which
        // the public catalogue renders too. Wave 6 deleted the one-line `AppState`
        // forward that used to sit in `request/provider/builders.rs`.
        async move {
            crate::handlers::public::system_modules_helpers::build_admin_keys_grouped_by_format_payload(
                self,
            )
            .await
        }
    }

    fn set_provider_catalog_key_learned_rpm_limit<'a>(
        &'a self,
        key_id: &'a str,
        learned_rpm_limit: Option<u32>,
        updated_at: Option<DateTime<Utc>>,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a
    {
        // The body is `aether_admin_provider::request::catalog` since wave 6 (the
        // CAS retry loop over the key's adaptive state). The method stays because
        // `endpoint_keys::mutations::update` and the app's import path name it.
        async move {
            aether_admin_provider::request::catalog::set_provider_catalog_key_learned_rpm_limit(
                &AdminAppState::new(self),
                key_id,
                learned_rpm_limit,
                updated_at,
            )
            .await
        }
    }

    fn perform_model_fetch_for_key<'a>(
        &'a self,
        provider_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<ModelFetchRunSummary, ContractError>> + Send + 'a {
        // TEMPORARY — the body is `model_fetch/runtime.rs`. The fetch is synchronous
        // here because the key routes answer with the model list the fetch wrote.
        async move {
            crate::model_fetch::perform_model_fetch_for_key(self, provider_id, key_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn build_admin_create_provider_endpoint_record<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        payload: AdminProviderEndpointCreateRequest,
    ) -> impl Future<Output = Result<StoredProviderCatalogEndpoint, String>> + Send + 'a {
        // The body is `aether_admin_provider::request::builders` since wave 6. `Err`
        // is the user-facing `400` detail, so it crosses verbatim. The method stays
        // because `endpoints_admin::create` names it.
        async move {
            aether_admin_provider::request::builders::build_admin_create_provider_endpoint_record(
                &AdminAppState::new(self),
                provider,
                payload,
            )
            .await
        }
    }

    fn build_admin_update_provider_endpoint_record<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        existing_endpoint: &'a StoredProviderCatalogEndpoint,
        patch: AdminProviderEndpointUpdatePatch,
    ) -> impl Future<Output = Result<StoredProviderCatalogEndpoint, String>> + Send + 'a {
        // As above; `endpoints_admin::update` is the caller that keeps the name.
        async move {
            aether_admin_provider::request::builders::build_admin_update_provider_endpoint_record(
                &AdminAppState::new(self),
                provider,
                existing_endpoint,
                patch,
            )
            .await
        }
    }

    // ---------------------------------------------------------------------
    // Wave 6: the request side's key-state writes
    //
    // Four capabilities, the plural model fetch and one `cfg(test)` echo. Every
    // one is a data write the caller cannot finish on its own — a cache drop, a
    // pool-score prune, or a per-record snapshot comparison — which is why they
    // are here rather than `state.data()`. See the crate's `host` module.
    // ---------------------------------------------------------------------

    fn compare_and_update_provider_catalog_key_adaptive_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyAdaptiveStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::compare_and_update_provider_catalog_key_adaptive_state(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn compare_and_update_provider_catalog_key_health_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyHealthStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::compare_and_update_provider_catalog_key_health_state(self, update)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn reset_provider_catalog_key_error_count<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::reset_provider_catalog_key_error_count(self, key_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_provider_catalog_keys<'a>(
        &'a self,
        keys: &'a [StoredProviderCatalogKey],
    ) -> impl Future<Output = Result<Option<Vec<StoredProviderCatalogKey>>, ContractError>> + Send + 'a
    {
        // Seals every row, writes the batch, drops the nine routing caches and
        // prunes the pool scores of the keys that went inactive.
        async move {
            AppState::update_provider_catalog_keys(self, keys)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn perform_model_fetch_for_keys<'a>(
        &'a self,
        provider_id: &'a str,
        key_ids: &'a BTreeSet<String>,
    ) -> impl Future<Output = Result<ModelFetchRunSummary, ContractError>> + Send + 'a {
        // TEMPORARY, and the twin of `perform_model_fetch_for_key`: both go away
        // when `model_fetch/` moves. The batch patch needs one run over a set of
        // keys, not N runs of the singular form.
        async move {
            crate::model_fetch::perform_model_fetch_for_keys(self, provider_id, key_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn record_provider_oauth_ephemeral_for_tests(
        &self,
        store: ProviderOAuthEphemeralStore,
        storage_key: &str,
        plaintext: &str,
    ) {
        // Three `cfg(test)`-only echo maps, so the app's own unit tests can assert
        // what a route wrote without a Redis round-trip. In a production build all
        // three are no-ops; the gate has to stay in the app.
        let recorded = match store {
            ProviderOAuthEphemeralStore::State => {
                self.save_provider_oauth_state_for_tests(storage_key, plaintext)
            }
            ProviderOAuthEphemeralStore::DeviceSession => {
                self.save_provider_oauth_device_session_for_tests(storage_key, plaintext)
            }
            ProviderOAuthEphemeralStore::BatchTask => {
                self.save_provider_oauth_batch_task_for_tests(storage_key, plaintext)
            }
        };
        let _ = recorded;
    }
}

/// The request headers one OAuth operation runs with.
///
/// `EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER` is set unconditionally: a token
/// endpoint may answer `302` to a regional host, and the executor must follow it
/// rather than report the redirect as the token.
fn admin_provider_oauth_execution_headers(
    headers: &axum::http::HeaderMap,
) -> BTreeMap<String, String> {
    let mut headers: BTreeMap<String, String> = headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|text| (name.as_str().to_string(), text.to_string()))
        })
        .collect();
    headers.insert(
        EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER.to_string(),
        "true".to_string(),
    );
    headers
}
