//! What the admin provider family needs from the process it runs in.
//!
//! The rule: anything a handler can reach through [`AdminHostCore::data`] or
//! [`AdminHostCore::runtime`] does not go on this trait. Catalogue reads and writes
//! stay because they do three things at once: seal or open the credential envelope,
//! write the row, and invalidate the routing caches and the scheduler epoch. A
//! `data()` call would hand the caller ciphertext and leave the caches stale.
//!
//! Types that never leave the binary keep their operation here: `Response<Body>` for
//! the batch bodies, `AdminAuditEvent` for audit attach, the app's task state for the
//! delete-task map ([`AdminProviderDeleteTask`] is the mirror). Methods marked
//! TEMPORARY are forwarders whose bodies still live in the app.
use std::future::Future;

use aether_admin_api::AdminHostCore;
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
use std::collections::BTreeSet;

use crate::endpoints_admin::payloads::{
    AdminProviderEndpointCreateRequest, AdminProviderEndpointUpdatePatch,
};
use crate::oauth::session::{
    ProviderOAuthHttpResponse, StoredAdminProviderOAuthDeviceSession, StoredAdminProviderOAuthState,
};
use crate::oauth_quota::ProviderOAuthCredentialFence;
use crate::shared::payloads::{
    AdminImportProviderModelsRequest, AdminProviderCreateRequest,
    AdminProviderKeyBatchUpdateRequest, AdminProviderModelCreateRequest,
    AdminProviderModelUpdatePatch, AdminProviderUpdatePatch,
};

/// What an admin provider handler may ask of the process it runs in.
///
/// [`AdminHostCore`] is a supertrait, so `H: ProviderHost` implies both. Errors are
/// [`ContractError`], converted once at the app's `impl`; two methods answer a `400` `String`.
pub trait ProviderHost: AdminHostCore {
    // ---------------------------------------------------------------------
    // 1. Catalog reads and writes that are not plain data-layer calls
    // ---------------------------------------------------------------------

    /// Read providers by id, opening each one's credential envelope.
    ///
    /// Not `data().list_provider_catalog_providers_by_ids()`: the app also opens, and
    /// when one generation behind re-seals, the stored secrets on the way out.
    fn read_provider_catalog_providers_by_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    /// Every key of every listed provider, with its credential envelope opened.
    fn list_provider_catalog_keys_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// Insert a provider (protecting its secrets) and invalidate routing caches.
    fn create_provider_catalog_provider<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        shift_existing_priorities_from: Option<i32>,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    /// As above, inside a routing group.
    ///
    /// Not an `Option<&str>` on the method above: a data-layer
    /// `InvalidInput("routing_group_not_found")` here maps to a `404`, not a `500`.
    fn create_provider_catalog_provider_in_routing_group<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        shift_existing_priorities_from: Option<i32>,
        routing_group_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    /// Update a provider (protecting its secrets) and invalidate routing caches.
    fn update_provider_catalog_provider<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. Provider models
    // ---------------------------------------------------------------------

    /// Whether `provider_model_name` is taken inside `provider_id`.
    ///
    /// A trait method, not `data()` plus a re-implemented predicate: the model create and
    /// update records consult exactly this check, and two copies would be two answers.
    fn admin_provider_model_name_exists<'a>(
        &'a self,
        provider_id: &'a str,
        provider_model_name: &'a str,
        exclude_model_id: Option<&'a str>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Validate one create request into the stored record shape.
    ///
    /// `Err` is the user-facing validation detail (`模型 'x' 已存在`, …) that the
    /// handler renders as a `400`; it is not a transport classification.
    fn build_admin_provider_model_create_record<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminProviderModelCreateRequest,
    ) -> impl Future<Output = Result<UpsertAdminProviderModelRecord, String>> + Send + 'a;

    /// Apply one patch to an existing provider model.
    fn build_admin_provider_model_update_record<'a>(
        &'a self,
        existing: &'a StoredAdminProviderModel,
        patch: AdminProviderModelUpdatePatch,
    ) -> impl Future<Output = Result<UpsertAdminProviderModelRecord, String>> + Send + 'a;

    /// Write one provider model and invalidate routing caches if it landed.
    fn create_admin_provider_model<'a>(
        &'a self,
        record: &'a UpsertAdminProviderModelRecord,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderModel>, ContractError>> + Send + 'a;

    /// As above, for an update.
    fn update_admin_provider_model<'a>(
        &'a self,
        record: &'a UpsertAdminProviderModelRecord,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderModel>, ContractError>> + Send + 'a;

    /// Delete one provider model and invalidate routing caches if it landed.
    fn delete_admin_provider_model<'a>(
        &'a self,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// The "assign global models" and "import from upstream" write payloads.
    ///
    /// Both are multi-model read-modify-write loops over the global-model
    /// catalogue; they belong to the model-management body the app still owns.
    fn build_admin_batch_assign_global_models_payload<'a>(
        &'a self,
        provider_id: &'a str,
        global_model_ids: Vec<String>,
    ) -> impl Future<Output = Result<Value, String>> + Send + 'a;

    fn build_admin_import_provider_models_payload<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminImportProviderModelsRequest,
    ) -> impl Future<Output = Result<Value, String>> + Send + 'a;

    /// The upstream models this provider may still import.
    ///
    /// `None` means "this process cannot answer" (no catalog or no global-model
    /// reader), which the handler renders as a `404` naming the provider.
    fn build_admin_provider_available_source_models_payload<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. Provider views and writes owned by submodules that have not moved
    // ---------------------------------------------------------------------

    /// One provider's key/global-model mapping preview.
    fn build_admin_provider_mapping_preview_payload<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    /// Validate one create request into the stored provider record, plus the
    /// priority shift the insert needs.
    fn build_admin_create_provider_record<'a>(
        &'a self,
        payload: AdminProviderCreateRequest,
    ) -> impl Future<Output = Result<(StoredProviderCatalogProvider, Option<i32>), String>> + Send + 'a;

    /// Apply one patch to an existing provider record.
    fn build_admin_update_provider_record<'a>(
        &'a self,
        existing: &'a StoredProviderCatalogProvider,
        patch: AdminProviderUpdatePatch,
    ) -> impl Future<Output = Result<StoredProviderCatalogProvider, String>> + Send + 'a;

    /// Create/refresh the fixed-type provider's templated endpoints.
    fn reconcile_admin_fixed_provider_template_endpoints<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a;

    /// Re-reconcile after the provider row changed, adopting the previous row.
    fn reconcile_admin_fixed_provider_template_endpoints_after_update<'a>(
        &'a self,
        previous_provider: &'a StoredProviderCatalogProvider,
        updated_provider: &'a StoredProviderCatalogProvider,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3b. The two endpoint writes behind the template reconciler
    // ---------------------------------------------------------------------

    /// Insert one generated endpoint and invalidate the routing caches.
    ///
    /// A `data()` write plus `invalidate_provider_routing_caches()`, which `data()` cannot
    /// express; a reconciler that forgot it would serve a stale endpoint list.
    fn create_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint: &'a StoredProviderCatalogEndpoint,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    /// As above, for an update.
    ///
    /// The reconciler calls it only when the row actually changed, so a periodic pass
    /// over providers that are already in step does no invalidation work.
    fn update_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint: &'a StoredProviderCatalogEndpoint,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3c. One function that is *temporarily* a capability
    // ---------------------------------------------------------------------

    // ---------------------------------------------------------------------
    // 4. Catalogue rows whose reads rewrite or decrypt
    // ---------------------------------------------------------------------

    /// Every provider, each credential envelope opened.
    ///
    /// Not `data().list_provider_catalog_providers()`: the app opens each row's secrets on
    /// the way out (re-sealing one a generation behind), which makes `proxy` renderable.
    fn list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, ContractError>> + Send + 'a;

    /// Every endpoint of the listed providers, each credential envelope opened.
    fn list_provider_catalog_endpoints_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    /// One provider's quota snapshot, read through the process's quota cache.
    ///
    /// The summary page asks once per provider on every render; the cache is what keeps
    /// a `page_size=20` dashboard from 20 queries a second.
    fn read_provider_quota_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProviderQuotaSnapshot>, ContractError>> + Send + 'a;

    /// Parse one key's stored `encrypted_auth_config` with the process key ring.
    ///
    /// `None` when the key has no auth config or it will not open: such a key has no
    /// plan/tier to report and nothing to log.
    fn parse_catalog_auth_config_json(
        &self,
        key: &StoredProviderCatalogKey,
    ) -> Option<serde_json::Map<String, Value>>;

    // ---------------------------------------------------------------------
    // 5. The request path, as the provider-query probe uses it
    // ---------------------------------------------------------------------

    /// One credential-scoped transport snapshot (provider + endpoint + key).
    fn read_provider_transport_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a;

    /// The proxy the process would use for this transport.
    fn resolve_transport_proxy_snapshot<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a;

    /// The process's OAuth resolve for this transport.
    ///
    /// The whole enum crosses rather than a header tuple: the standard and image
    /// adapters want `Header`, the Kiro adapter wants `Kiro`, and the crate splits them.
    fn resolve_local_oauth_request_auth<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<LocalResolvedOAuthRequestAuth>, ContractError>> + Send + 'a;

    /// Re-read the Antigravity project id and attach it to the transport.
    ///
    /// `None` when the transport is not Antigravity or the metadata could not be
    /// hydrated; the caller then reports the same "auth unsupported" as before.
    fn hydrate_antigravity_project_metadata_for_transport<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<GatewayProviderTransportSnapshot>> + Send + 'a;

    /// Execute one plan through the process's execution runtime, synchronously.
    fn execute_execution_runtime_sync_plan<'a>(
        &'a self,
        trace_id: Option<&'a str>,
        plan: &'a ExecutionPlan,
    ) -> impl Future<Output = Result<ExecutionResult, ContractError>> + Send + 'a;

    /// Run `aether-model-fetch`'s management fetch over these transports.
    ///
    /// One call rather than the three `ModelFetchTransportRuntime` capabilities, whose
    /// runtime is `AppState`. `Err` is already the redacted string the probe shows.
    fn fetch_models_from_transports_for_management<'a>(
        &'a self,
        transports: &'a [GatewayProviderTransportSnapshot],
        codex_client_version: Option<&'a str>,
    ) -> impl Future<Output = Result<ModelsFetchOutcome, String>> + Send + 'a;

    /// The opaque Codex management catalogue for one key, if the process has one.
    fn read_codex_management_catalog<'a>(
        &'a self,
        provider_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Option<CodexManagementCatalog>> + Send + 'a;

    /// Write the Codex management catalogue back after a native `models` response.
    fn store_codex_management_catalog<'a>(
        &'a self,
        catalog: &'a CodexManagementCatalog,
        transports: &'a [GatewayProviderTransportSnapshot],
        models: Vec<Value>,
        etag: Option<&'a str>,
    ) -> impl Future<Output = ()> + Send + 'a;

    /// Store the per-key upstream-model blob the runtime path reads.
    fn write_upstream_models_cache<'a>(
        &'a self,
        provider_id: &'a str,
        key_id: &'a str,
        models: &'a [Value],
    ) -> impl Future<Output = ()> + Send + 'a;

    /// Write one `upstream_metadata` namespace and invalidate routing caches.
    ///
    /// The write alone is a `data()` call; a probe that updated metadata without dropping
    /// the caches would keep serving the pre-probe plan/tier.
    fn upsert_provider_catalog_key_upstream_metadata_namespace<'a>(
        &'a self,
        key_id: &'a str,
        namespace: &'a str,
        value: &'a Value,
        updated_at: Option<u64>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Persist one request-candidate row, through the process's candidate queue.
    ///
    /// The queue belongs to `AppState`; the row is the one a live request would write,
    /// which is what puts an admin model test in the console's trace view.
    fn upsert_request_candidate<'a>(
        &'a self,
        record: UpsertRequestCandidateRecord,
    ) -> impl Future<Output = Result<Option<StoredRequestCandidate>, ContractError>> + Send + 'a;

    /// Finalize one synthetic sync report into its JSON body.
    ///
    /// `provider_api_format` is the only value the app needs beyond the report. The crate
    /// gets the parsed body back, never the app's `LocalCoreSyncFinalizeOutcome`.
    fn finalize_local_sync_report_body<'a>(
        &'a self,
        route_path: &'a str,
        trace_id: &'a str,
        provider_api_format: &'a str,
        report: &'a GatewaySyncReportRequest,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 6. Process memory
    // ---------------------------------------------------------------------

    /// One queued/running provider-delete task, by id.
    fn get_provider_delete_task(&self, task_id: &str) -> Option<AdminProviderDeleteTask>;

    /// Queue a background provider delete; `None` when the provider is gone.
    ///
    /// `Some(task_id)` may be an existing task for the same provider, since the host
    /// reserves one active delete per provider.
    fn submit_provider_delete_task<'a>(
        &'a self,
        provider_id: &'a str,
        created_by: Option<&'a str>,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 7. Audit attach
    // ---------------------------------------------------------------------

    // ---------------------------------------------------------------------
    // 8. Catalogue rows whose reads decrypt, and one write that invalidates
    // ---------------------------------------------------------------------

    /// One page of a provider's keys, each credential envelope opened.
    ///
    /// Pages in the data layer when neither a status filter nor a score sort is in play;
    /// `data().list_provider_catalog_key_page` would hand back ciphertext.
    fn list_provider_catalog_key_page<'a>(
        &'a self,
        query: &'a ProviderCatalogKeyListQuery,
    ) -> impl Future<Output = Result<StoredProviderCatalogKeyPage, ContractError>> + Send + 'a;

    /// Keys by id, each credential envelope opened.
    ///
    /// The pool's score list knows only member ids, and this is that read plus the
    /// opening step, so `data()` cannot answer it.
    fn read_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// Swap a provider's `config` iff it still holds `expected_config`.
    ///
    /// A `data()` call plus `invalidate_provider_routing_caches()` when the swap lands;
    /// leaving that to each caller would let one serve the pre-save config.
    fn compare_and_swap_provider_catalog_provider_config<'a>(
        &'a self,
        update: &'a ProviderCatalogProviderConfigCasUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// The proxy an admin connector config resolves to.
    ///
    /// Reads the process's proxy-node catalogue and its unavailable-snapshot vocabulary, so
    /// `connector_config` alone cannot build it. `None` means no proxy.
    fn resolve_admin_connector_proxy_snapshot<'a>(
        &'a self,
        connector_config: Option<&'a Map<String, Value>>,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a;

    /// The process key ring: every sealed envelope in this process uses it.
    ///
    /// A `&dyn SecretKeyRing` rather than seal/open wrappers, because the envelope
    /// arithmetic is a leaf function that takes the ring. `Send + Sync` is on the ring.
    fn provider_ops_secret_key_ring(&self) -> &dyn SecretKeyRing;

    // ---------------------------------------------------------------------
    // 9. The pool batch mutations whose bodies still live in the app
    // ---------------------------------------------------------------------

    /// Import a key batch: infer api formats, dedupe, seal, insert.
    ///
    /// The body lives in the app: the loop reads the endpoint list, the keys, their
    /// decrypted API keys and the key ring, so the crate asks for the rendered response.
    fn build_admin_pool_batch_import_response<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminPoolBatchImportRequest,
    ) -> impl Future<Output = Result<Response<Body>, ContractError>> + Send + 'a;

    /// Enable, disable, re-proxy, re-fingerprint, re-settings or delete one key set.
    fn build_admin_pool_batch_action_response<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminPoolBatchActionRequest,
    ) -> impl Future<Output = Result<Response<Body>, ContractError>> + Send + 'a;

    /// Patch many keys, then re-seed pool scores and refetch models if needed.
    ///
    /// The heaviest of the four: the patch builder and the model-fetch decision live in the app,
    /// so the crate asks for the rendered response rather than re-deriving them.
    fn build_admin_pool_batch_update_response<'a>(
        &'a self,
        provider_id: &'a str,
        payload: AdminProviderKeyBatchUpdateRequest,
    ) -> impl Future<Output = Result<Response<Body>, ContractError>> + Send + 'a;

    /// Delete every known-banned key, with the Codex credential CAS.
    fn build_admin_pool_cleanup_banned_keys_response<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<Response<Body>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 9b. The provider-OAuth transport and its URL overrides
    // ---------------------------------------------------------------------

    /// The token URL one OAuth operation uses, with this process's override.
    ///
    /// `default_token_url` is the adapter's built-in endpoint. The override map is
    /// `#[cfg(test)]`-only, which is why this is a host method: the gate stays in the app.
    fn provider_oauth_token_url(&self, provider_type: &str, default_token_url: &str) -> String;

    /// Run one OAuth HTTP request through the process's OAuth transport.
    ///
    /// A bare `reqwest` call cannot stand in: a token request must honour the resolved
    /// proxy, the body limits, the retry rules and the telemetry. `Err` is already redacted.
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
    ) -> impl Future<Output = Result<ProviderOAuthHttpResponse, String>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 10. Catalogue writes that also drop a cache
    //
    // Each is a data write plus a decision the data layer cannot make: which caches
    // the write invalidates, which pool-score members it orphans, or whether the row
    // still holds the credential the caller planned against.
    // ---------------------------------------------------------------------

    /// Insert one key: seal it, write it, drop the routing caches if it landed.
    ///
    /// `Ok(None)` means the writer is not configured. The returned row has its
    /// envelopes open, like every other catalogue read here.
    fn create_provider_catalog_key<'a>(
        &'a self,
        key: &'a StoredProviderCatalogKey,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// Apply one admin-state CAS update to a key, sealing the incoming row.
    ///
    /// The app protects the row's credential fields before the write and invalidates the
    /// routing caches after; `data()` would make both callers repeat that.
    fn compare_and_update_provider_catalog_key_admin_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyAdminCasUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Delete one key, its pool-score member, and the routing caches.
    ///
    /// Three steps in one: a key that is gone must not keep contributing a pool score, so
    /// "delete" here can never be just the row.
    fn delete_provider_catalog_key<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// CAS-delete a key's OAuth credential, then its pool-score member and caches.
    ///
    /// The Codex probe deletes a credential it proved unusable. The delete is fenced on
    /// the credential it saw, because a refresh may have replaced it in the meantime.
    fn compare_and_delete_provider_catalog_key_oauth_credential<'a>(
        &'a self,
        delete: &'a ProviderCatalogKeyOAuthCredentialCasDelete,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Remove the catalogue rows a delete referenced, and their pool scores.
    ///
    /// `endpoint_ids` and `key_ids` are the rows being removed; the per-key pool-score
    /// members go too, because the data layer's own cleanup does not know about them.
    fn cleanup_deleted_provider_catalog_refs<'a>(
        &'a self,
        provider_id: &'a str,
        provider_deleted: bool,
        endpoint_ids: &'a [String],
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a;

    /// Write one `upstream_metadata` namespace under a CAS expectation.
    ///
    /// The transport snapshots are invalidated even when the CAS misses: the retry has to
    /// re-read the metadata it lost the race on, or it would retry against the same value.
    fn update_provider_catalog_key_runtime_metadata<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyRuntimeMetadataUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Apply one OAuth-runtime CAS update to a key, fenced on its credential.
    ///
    /// Validates both envelopes, refuses an incomplete fence, writes, then invalidates the
    /// transport snapshot cache. `Ok(false)` is a CAS miss ("授权期间 Key 认证信息已变更").
    fn compare_and_update_provider_catalog_key_oauth_runtime_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyOAuthRuntimeStateCasUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Patch one key's `status_snapshot`, invalidating the runtime caches if it
    /// landed.
    fn update_provider_catalog_key_status_snapshot<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyStatusSnapshotUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Write one key's OAuth runtime fields (`oauth_invalid_at` / `_reason`).
    ///
    /// Clears the transport snapshot cache rather than the routing caches: these fields
    /// are read by credential resolution, not by routing.
    fn update_provider_catalog_key_oauth_runtime_state<'a>(
        &'a self,
        key_id: &'a str,
        oauth_invalid_at: Option<DateTime<Utc>>,
        oauth_invalid_reason: Option<&'a str>,
        updated_at: Option<DateTime<Utc>>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Reset one key's recovery state, fenced on the `auth_config` the caller wrote.
    ///
    /// `Ok(None)` means the fence moved, which the OAuth flows report as "the key changed
    /// during authorization" rather than as a failure.
    fn reset_provider_catalog_key_recovery_state_fenced<'a>(
        &'a self,
        key_id: &'a str,
        expected_encrypted_auth_config: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// The strong-consistency key read, with envelopes opened.
    ///
    /// Not `read_provider_catalog_keys_by_ids`: the quota probe's fencing loop must see a
    /// row another process just committed, not a cached one.
    fn list_provider_catalog_keys_by_ids_strong<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// The credential identity a transport was planned against, if it still holds.
    ///
    /// Re-reads the key and checks its `auth_config` still says what the transport resolved,
    /// so a refresh started against one credential cannot land on the one that replaced it.
    fn capture_provider_transport_credential_fence<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<ProviderOAuthCredentialFence>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 11. The OAuth state machine
    //
    // The stored-nonce and device-session records, the batch workers' task payloads,
    // the refresh cache and its failure fencing. All of them seal with the process key
    // ring and store under a purpose-derived runtime key, which is why none is a
    // `data()` call.
    // ---------------------------------------------------------------------

    /// Store one authorization record and answer with its nonce.
    ///
    /// The app generates the nonce and `created_at`, seals the record and writes it to the
    /// runtime KV with the OAuth-state TTL. `Err` is `SERVICE_UNAVAILABLE` when it is down.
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
    ) -> impl Future<Output = Result<String, ContractError>> + Send + 'a;

    /// Read one authorization record without consuming it.
    ///
    /// `complete` peeks first and consumes second, which is how a double-submitted callback
    /// is rejected. An invalid or unopenable record is a `Client { status: 400 }`.
    fn load_provider_oauth_state<'a>(
        &'a self,
        nonce: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderOAuthState>, ContractError>> + Send + 'a;

    /// Read and delete one authorization record, atomically.
    fn consume_provider_oauth_state<'a>(
        &'a self,
        nonce: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderOAuthState>, ContractError>> + Send + 'a;

    /// Store one batch/cookie/agent-identity task payload.
    ///
    /// The app validates the task id and payload shape, seals the JSON and writes
    /// it with the 24-hour task TTL.
    fn save_provider_oauth_batch_task_payload<'a>(
        &'a self,
        task_id: &'a str,
        task_state: &'a Value,
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a;

    /// Read one task payload back, with its status projection applied.
    ///
    /// `None` covers "not found", "belongs to another provider" and "will not open": all
    /// three answer the status route with "任务不存在或已过期".
    fn read_provider_oauth_batch_task_payload<'a>(
        &'a self,
        provider_id: &'a str,
        task_id: &'a str,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send + 'a;

    /// Store one device-authorization session with its TTL.
    ///
    /// `Err` is a rendered `Response<Body>`: `400` for an invalid session, `503` for an
    /// unavailable store, returned unchanged by the device routes.
    fn save_provider_oauth_device_session<'a>(
        &'a self,
        session_id: &'a str,
        session: &'a StoredAdminProviderOAuthDeviceSession,
        ttl_seconds: u64,
    ) -> impl Future<Output = Result<(), Response<Body>>> + Send + 'a;

    /// Read one device session back.
    ///
    /// A malformed id is a `Client { status: 400 }`; a missing session is
    /// `Ok(None)`, which the poll route renders as `status: "expired"`.
    fn read_provider_oauth_device_session<'a>(
        &'a self,
        session_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderOAuthDeviceSession>, ContractError>>
           + Send
           + 'a;

    /// Kiro IDC: register one OIDC client for a device authorization.
    ///
    /// `Err` is the rendered `400` ("注册 OIDC 客户端失败: <code>") — the app already
    /// classified the upstream answer and the route must not re-derive it.
    fn register_admin_kiro_device_oidc_client<'a>(
        &'a self,
        region: &'a str,
        start_url: &'a str,
        proxy: Option<ProxySnapshot>,
    ) -> impl Future<Output = Result<Value, Response<Body>>> + Send + 'a;

    /// Kiro IDC: start the device authorization for a registered client.
    fn start_admin_kiro_device_authorization<'a>(
        &'a self,
        region: &'a str,
        client_id: &'a str,
        client_secret: &'a str,
        start_url: &'a str,
        proxy: Option<ProxySnapshot>,
    ) -> impl Future<Output = Result<Value, Response<Body>>> + Send + 'a;

    /// Kiro IDC: poll the device token once.
    ///
    /// Unlike the two above it answers `Ok` even for `authorization_pending`: the payload's
    /// own `_error` flag is part of the poll result.
    fn poll_admin_kiro_device_token<'a>(
        &'a self,
        region: &'a str,
        client_id: &'a str,
        client_secret: &'a str,
        device_code: &'a str,
        proxy: Option<ProxySnapshot>,
    ) -> impl Future<Output = Result<Value, Response<Body>>> + Send + 'a;

    /// The proxy one provider-OAuth operation runs through.
    ///
    /// `temporary_proxy_node_id` is the operator's per-request choice; `configured_proxies`
    /// is the fallback chain (endpoint, then provider). The resolver owns the precedence.
    fn resolve_admin_provider_oauth_operation_proxy_snapshot<'a>(
        &'a self,
        temporary_proxy_node_id: Option<&'a str>,
        configured_proxies: &'a [Option<&'a Value>],
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a;

    /// One credential-scoped transport snapshot, bypassing the snapshot cache.
    ///
    /// The OAuth flows read the transport right after writing a credential, so the cached
    /// snapshot is exactly the one that must not be used. No format-conversion override.
    fn read_provider_transport_snapshot_uncached<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a;

    /// Force one OAuth refresh now, through the process's refresh pipeline.
    ///
    /// `None`: another process held the refresh lease, which the route reports as `400`.
    /// `Err`: [`LocalOAuthRefreshError`], whose 400/401/403 split drives the auto-remove.
    fn force_local_oauth_refresh_entry<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<CachedOAuthEntry>, LocalOAuthRefreshError>> + Send + 'a;

    /// Record that one key's refresh failed, fence-first.
    ///
    /// Returns whether the key was auto-removed: a credential the provider proved unusable is
    /// dropped. `access_token_invalid_proven` says whether the access token is dead too.
    fn persist_local_oauth_refresh_failure_state<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
        status_code: u16,
        body_excerpt: &'a str,
        access_token_invalid_proven: bool,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Drop one key's cached refresh entry.
    ///
    /// Called after every credential write: the cache holds the previous credential's
    /// resolved auth, and serving it would send a token the operator just replaced.
    fn invalidate_local_oauth_refresh_entry<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = bool> + Send + 'a;

    /// Which proxy source a transport resolved to, as the request path names it.
    ///
    /// `Option<&'static str>` is the vocabulary the request path logs (`"key"`,
    /// `"endpoint"`, `"provider"`, …); a crate-side enum would respell it.
    fn resolve_transport_proxy_source<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<&'static str>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 12. Whose decision it is that an account is busy
    // ---------------------------------------------------------------------

    /// Take the distributed account locks this provider family owns.
    ///
    /// `codex` takes one lock per identity facet, `claude_code` one per account, other fixed
    /// types none. The derivation stays here so two processes cannot take different locks.
    fn acquire_provider_oauth_account_locks<'a>(
        &'a self,
        provider_type: &'a str,
        provider_id: &'a str,
        auth_config: &'a Map<String, Value>,
        operation: &'a str,
    ) -> impl Future<
        Output = Result<
            Vec<RuntimeLockLease>,
            crate::oauth::duplicates::ProviderOAuthAccountLockError,
        >,
    > + Send
           + 'a;

    /// The OAuth account this provider already holds, if one matches.
    ///
    /// `Ok(None)` means insert, `Ok(Some(key))` a replaceable row (update it), and
    /// `Err(detail)` a live row whose `detail` the handler renders as a conflict.
    fn find_duplicate_provider_oauth_key<'a>(
        &'a self,
        provider_id: &'a str,
        auth_config: &'a Map<String, Value>,
        exclude_key_id: Option<&'a str>,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, String>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 13. The one temporary capability of `oauth_quota`
    // ---------------------------------------------------------------------

    /// TEMPORARY: fire and forget, refresh one account's state after a credential write.
    ///
    /// The body is `spawn_fire_and_forget` over an owned `AppState` and the future must
    /// outlive the request, so the app keeps the spawn and clones the host into the task.
    fn spawn_provider_oauth_account_state_refresh_after_update(
        &self,
        provider: StoredProviderCatalogProvider,
        key_id: String,
        proxy_override: Option<ProxySnapshot>,
    );

    // ---------------------------------------------------------------------
    // 14. Process identity and log redaction
    //
    // The same two methods `AdminSystemHost` carries. Both are one-liners in the app
    // and neither is data-layer or runtime state.
    // ---------------------------------------------------------------------

    /// The name this process writes into run rows.
    fn local_instance_id(&self) -> &str;

    // ---------------------------------------------------------------------
    // 15. Endpoints, key edits and the delete-task map
    //
    // The endpoint family's six permanent capabilities, one view builder whose body is
    // the public catalogue's, and the four temporary ones the trees that have not moved
    // still own.
    // ---------------------------------------------------------------------

    /// Endpoints by id, each credential envelope opened.
    ///
    /// Not `data().list_provider_catalog_endpoints_by_ids()`: the app opens each row's
    /// secrets on the way out, which is what makes `header_rules` and `config` renderable.
    fn read_provider_catalog_endpoints_by_ids<'a>(
        &'a self,
        endpoint_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    /// Replace one key: seal it, write it, drop the caches, prune its score.
    ///
    /// None of the three steps is optional: `api_formats` is the set the scheduler reads, and
    /// an inactive key must stop contributing a pool score. The endpoint delete uses it.
    fn update_provider_catalog_key<'a>(
        &'a self,
        key: &'a StoredProviderCatalogKey,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// Delete one endpoint and invalidate the routing caches if it landed.
    ///
    /// A `data()` write cannot express "and now drop the nine caches", and an endpoint
    /// list served from a stale cache would keep a deleted format routable.
    fn delete_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Delete one provider row and invalidate the routing caches if it landed.
    ///
    /// The last step of the background delete task. `false` means another process finished
    /// first, which the task reports as `failed`.
    fn delete_provider_catalog_provider<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Clear one key's OAuth-invalid marker, re-syncing the two caches it touched.
    ///
    /// Clears `oauth_invalid_at` / `oauth_invalid_reason` and re-derives `status_snapshot`.
    /// The invalidation must precede the status patch, so no error path leaves a stale one.
    fn clear_provider_catalog_key_oauth_invalid_marker<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Store (or overwrite) one provider-delete task in the process's task map.
    ///
    /// The write half of [`get_provider_delete_task`](Self::get_provider_delete_task); the
    /// runner calls it after every stage so the polling route can render a percentage.
    fn put_provider_delete_task(&self, task: &AdminProviderDeleteTask);

    /// The console's "keys grouped by api format" matrix.
    ///
    /// The public catalogue renders the same body. Two copies would let the two views
    /// disagree about which keys exist, so the admin route asks for the payload.
    fn build_admin_keys_grouped_by_format_payload<'a>(
        &'a self,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    /// Set one key's `learned_rpm_limit` under a CAS on the adaptive state.
    ///
    /// A forwarder into [`crate::request::catalog`], kept on the trait because app-side
    /// callers name it. It retries the CAS, so a live key's adaptive state survives an edit.
    fn set_provider_catalog_key_learned_rpm_limit<'a>(
        &'a self,
        key_id: &'a str,
        learned_rpm_limit: Option<u32>,
        updated_at: Option<DateTime<Utc>>,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// TEMPORARY: run `aether-model-fetch`'s fetch for one key, synchronously.
    ///
    /// Called when a create or a patch turned `auto_fetch_models` on or changed the filters:
    /// a saved key is expected to have its models, so an empty fetch fails the request.
    fn perform_model_fetch_for_key<'a>(
        &'a self,
        provider_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<ModelFetchRunSummary, ContractError>> + Send + 'a;

    /// TEMPORARY: the same fetch for a whole set of keys, in one run.
    ///
    /// The batch patch answers `{requested, attempted, succeeded, failed, skipped}`. One run
    /// over the set is not N runs of the singular method: each catalogue is fetched once.
    fn perform_model_fetch_for_keys<'a>(
        &'a self,
        provider_id: &'a str,
        key_ids: &'a BTreeSet<String>,
    ) -> impl Future<Output = Result<ModelFetchRunSummary, ContractError>> + Send + 'a;

    /// Validate one create request into a stored endpoint record.
    ///
    /// A forwarder into [`crate::request::builders`]; `endpoints_admin::create` names it.
    /// `Err` is the user-facing `400` detail (an `api_format` mismatch, a bad `max_retries`).
    fn build_admin_create_provider_endpoint_record<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        payload: AdminProviderEndpointCreateRequest,
    ) -> impl Future<Output = Result<StoredProviderCatalogEndpoint, String>> + Send + 'a;

    /// As above, for an update patch.
    ///
    /// Applies the field-presence map, re-normalizes the base URL, re-validates the stream
    /// policy and the Anthropic profile when `config` moved. Forwarder into the same module.
    fn build_admin_update_provider_endpoint_record<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        existing_endpoint: &'a StoredProviderCatalogEndpoint,
        patch: AdminProviderEndpointUpdatePatch,
    ) -> impl Future<Output = Result<StoredProviderCatalogEndpoint, String>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 16. The key-state writes the request side owns, the batch fetch, and one
    //     `cfg(test)` echo
    //
    // Everything else `request/` touches is above, is `state.data()` /
    // `state.runtime()`, or is a leaf function in a support crate.
    // ---------------------------------------------------------------------

    /// CAS one key's adaptive state, then drop the caches that read it.
    ///
    /// Not `data().compare_and_update_provider_catalog_key_adaptive_state()`: the caches are
    /// invalidated on both outcomes, because a conflict changed the row this one re-reads.
    fn compare_and_update_provider_catalog_key_adaptive_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyAdaptiveStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// CAS one key's health snapshot, then drop the health-routing caches.
    ///
    /// The invalidation is unconditional and covers the conflict path, which is where the
    /// retry in [`crate::request::catalog`] gets its fresh snapshot.
    fn compare_and_update_provider_catalog_key_health_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyHealthStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Zero one key's error counter, then drop the health-routing caches if it landed.
    fn reset_provider_catalog_key_error_count<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Replace a batch of keys: seal each, write them, drop the caches, prune scores.
    ///
    /// The plural sibling of [`update_provider_catalog_key`](Self::update_provider_catalog_key).
    /// Nine routing caches and the pool scores of the keys that went inactive go with it.
    fn update_provider_catalog_keys<'a>(
        &'a self,
        keys: &'a [StoredProviderCatalogKey],
    ) -> impl Future<Output = Result<Option<Vec<StoredProviderCatalogKey>>, ContractError>> + Send + 'a;

    /// Echo one sealed ephemeral payload into the process's `cfg(test)` sight-glass.
    ///
    /// The `AppState::save_provider_oauth_*_for_tests` hooks are `#[cfg(test)]`-empty in a
    /// production build; the gate has to stay in the app, so this is a host method.
    fn record_provider_oauth_ephemeral_for_tests(
        &self,
        store: ProviderOAuthEphemeralStore,
        storage_key: &str,
        plaintext: &str,
    );
}

/// Which of the three ephemeral stores one test echo belongs to.
///
/// Only [`ProviderHost::record_provider_oauth_ephemeral_for_tests`] takes it: the app
/// keeps one `StdMutex<HashMap<..>>` per store, and the crate cannot name them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderOAuthEphemeralStore {
    /// `provider_oauth_state:*` — the authorization record `start` wrote.
    State,
    /// `device_auth_session:*` — the Kiro/xAI device authorization.
    DeviceSession,
    /// `provider_oauth_batch_task:*` — one batch/cookie/agent-identity task.
    BatchTask,
}

/// One provider-delete task, as this crate sees it.
///
/// The field-for-field mirror the family renders `crud::delete_task`'s payloads from.
/// `status` is carried verbatim (`pending` / `running` / `completed` / `failed`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdminProviderDeleteTask {
    pub task_id: String,
    pub provider_id: String,
    pub status: String,
    pub stage: String,
    pub total_keys: usize,
    pub deleted_keys: usize,
    pub total_endpoints: usize,
    pub deleted_endpoints: usize,
    pub message: String,
}
