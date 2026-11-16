//! What the admin provider family needs from the process it runs in.
//!
//! # The rule, applied
//!
//! "Anything a handler can reach through [`AdminHostCore::data`] or
//! [`AdminHostCore::runtime`] does not go on this trait." The three directories
//! this crate was cut from (`shared/`, `crud/`, `models/`) spelled 33 distinct
//! `state.*` methods, 55 calls in total. The rule sends five of the 33 to
//! `state.data()` — every one of them was app-side body of the exact shape
//!
//! ```ignore
//! self.data.<same_name>(..).await.map_err(|err| GatewayError::Internal(err.to_string()))
//! ```
//!
//! and is now `state.data().<same_name>(..)` with
//! [`data_layer_error`](aether_admin_observability::host::data_layer_error) where
//! the old body flattened the error:
//!
//! | moved to `data()` | call sites | app body |
//! | --- | --- | --- |
//! | `has_provider_catalog_data_reader` | 7 | `self.data.has_provider_catalog_reader()` |
//! | `has_provider_catalog_data_writer` | 2 | `self.data.has_provider_catalog_writer()` |
//! | `has_global_model_data_reader` | 2 | `self.data.has_global_model_reader()` |
//! | `list_admin_provider_models` | 1 | one-line forward |
//! | `get_admin_provider_model` | 3 | one-line forward |
//!
//! Two more were never `state.*` calls at all: `fixed_provider_template` is a
//! pure static lookup in `aether-provider-transport`, so the crate calls the
//! leaf function directly, and `state.as_ref()` is an inherent method of
//! [`AdminAppState`](aether_admin_api::AdminAppState).
//!
//! # Wave 2 added seventeen and removed seven
//!
//! `query/`, `summary/` and `pool/` brought 38 distinct `state.*` methods. The
//! rule kept ten of them off this trait entirely:
//!
//! * nine are one-line `data()` forwards — `list_provider_model_stats`,
//!   `list_active_global_model_ids_by_provider_ids`,
//!   `list_provider_catalog_key_summaries_by_provider_ids`,
//!   `list_provider_catalog_key_stats_by_provider_ids`,
//!   `list_finalized_request_candidates_by_endpoint_ids_since`,
//!   `has_request_candidate_data_reader`, `has_request_candidate_data_writer`,
//!   `has_provider_catalog_data_writer`, `list_admin_provider_models`;
//! * `runtime_state()` is `runtime()`, which [`AdminHostCore`] already had.
//!
//! Seven of the twelve "later wave" methods are gone because their bodies now
//! live in this crate: `build_admin_providers_payload`,
//! `build_admin_providers_summary_payload`, `build_admin_provider_summary_payload`,
//! `build_admin_provider_health_monitor_payload`,
//! `build_admin_provider_pool_status_payload`,
//! `clear_admin_provider_pool_cooldown` and `reset_admin_provider_pool_cost`.
//! `crud/` calls them as plain functions. The remaining five
//! (`build_admin_provider_mapping_preview_payload`, `build_admin_create_provider_record`,
//! `build_admin_update_provider_record` and the two `reconcile_*`) still belong
//! to `delete_task` and `write/provider/`, which are wave 4.
//!
//! # Wave 3 added nine and avoided one
//!
//! `pool_admin/` and `ops/` spelled 26 distinct `state.*` methods plus four
//! `crate::`-rooted app modules. The rule kept most of them off this trait:
//!
//! * **`data()`.** `has_provider_catalog_data_reader` (8),
//!   `has_provider_catalog_data_writer` (5),
//!   `list_provider_catalog_key_stats_by_provider_ids`,
//!   `get_pool_member_scores_by_ids`, `list_pool_member_scores` and
//!   `summarize_usage_by_provider_api_key_windows` are all one-line forwards with
//!   a `DataLayerError`; the crate calls them directly and narrows with
//!   [`data_layer_error`](aether_admin_observability::host::data_layer_error).
//! * **`runtime()`.** Six `runtime_state()` call sites — the pool overview's
//!   cooldown counts, hot-set lengths and demand snapshots, the balance cache's
//!   KV reads/writes, and the two `is_memory()` decisions.
//! * **Already on the trait.** `parse_catalog_auth_config_json` (4),
//!   `read_provider_catalog_providers_by_ids` (8),
//!   `list_provider_catalog_keys_by_provider_ids` (2),
//!   `list_provider_catalog_endpoints_by_provider_ids` (6),
//!   `list_provider_catalog_providers` (2), `execute_execution_runtime_sync_plan`,
//!   `attach_admin_audit_response` (4) and `get_provider_delete_task`.
//! * **Pure functions, moved into the crate.** `provider_key_pool_score_scope`
//!   and `provider_key_pool_score_id` (see `pure.rs`), the
//!   `POOL_QUOTA_PROBE_MAX_KEYS_PER_PROVIDER` read, and the response-body
//!   decoders behind `ops/providers/verify/request.rs`.
//! * **A leaf crate.** `spawn_fire_and_forget` + `TASK_KEY_PROVIDER_BALANCE_REFRESH`
//!   are `aether-task-runtime`, and the Provider Ops envelope arithmetic is
//!   `aether-system-config`.
//!
//! One method was **avoided**: `get_admin_pool_batch_delete_task_for_provider`
//! was three checks over the task map — "exists", "belongs to this provider",
//! "404 otherwise" — and the map was already reachable through
//! `get_provider_delete_task`, so `pool_admin::batch_routes::task_status` does the
//! checks itself.
//!
//! The nine that are here:
//!
//! | method | why not `data()` |
//! | --- | --- |
//! | `list_provider_catalog_key_page` | pages in the data layer, then opens every credential envelope |
//! | `read_provider_catalog_keys_by_ids` | name + envelope opening |
//! | `compare_and_swap_provider_catalog_provider_config` | `data()` write, then nine routing caches + the scheduler epoch |
//! | `resolve_admin_connector_proxy_snapshot` | reads the proxy-node catalogue and its unavailable-snapshot vocabulary |
//! | `provider_ops_secret_key_ring` | the encryption keys are not data-layer state and not runtime state |
//! | `build_admin_pool_batch_{import,action,update}_response` | the bodies are `request/provider/tasks.rs`, wave 5 |
//! | `build_admin_pool_cleanup_banned_keys_response` | as above, plus the Codex credential CAS |
//!
//! The four batch mutations cross as `Response<Body>` rather than as
//! `(StatusCode, Value)`: each is already a rendered response in the app, the
//! crate returns one from every route, and re-shaping it would mean buffering the
//! body back out for no reader.
//!
//! # Why the remaining 39 are here
//!
//! 1. **Catalog reads and writes that are not reads/writes.** Every one of
//!    `read_provider_catalog_providers_by_ids`, `list_provider_catalog_keys_by_provider_ids`,
//!    `create_provider_catalog_provider`, `create_provider_catalog_provider_in_routing_group`
//!    and `update_provider_catalog_provider` interleaves three host capabilities:
//!    `protect_provider_catalog_provider` / `open_provider_catalog_provider`
//!    (the key ring), the data write, and `invalidate_provider_routing_caches`
//!    (nine `AppState`-local caches plus the scheduler-affinity epoch). Routing
//!    them through `data()` would hand the caller ciphertext where it expects
//!    plaintext and leave nine caches stale. Splitting them into "give me the
//!    key ring" plus "invalidate" would be three methods instead of one and
//!    would move the ordering guarantee to every caller. The same argument covers
//!    `list_provider_catalog_providers`, `list_provider_catalog_endpoints_by_provider_ids`
//!    and `upsert_provider_catalog_key_upstream_metadata_namespace`, which wave 2
//!    added.
//! 2. **Writes that invalidate routing caches.** `create_admin_provider_model`,
//!    `update_admin_provider_model`, `delete_admin_provider_model` are a data
//!    write plus `invalidate_provider_routing_caches()` when the row changed.
//!    The `data()` call cannot express "and now drop the process's routing
//!    caches", and forgetting it in the crate would serve stale provider
//!    catalogues until some unrelated write invalidated them.
//! 3. **Model-write orchestration the app owns.** `admin_provider_model_name_exists`,
//!    `build_admin_provider_model_create_record`, `build_admin_provider_model_update_record`,
//!    `build_admin_import_provider_models_payload`,
//!    `build_admin_batch_assign_global_models_payload` and
//!    `build_admin_provider_available_source_models_payload` live in
//!    `apps/aether-gateway/src/handlers/admin/request/models.rs`. They are
//!    reachable from this crate as capabilities but their *bodies* are not part
//!    of the directories that moved, so they stay in the app and the trait
//!    forwards. Their `Err` type is the app's user-facing validation `String`,
//!    kept verbatim: the handlers render it as a `400` detail, so re-wrapping it
//!    as a `ContractError` would lose the classification the crate would then
//!    have to reconstruct.
//! 4. **The request path, as a capability.** The provider-query probe and the
//!    local model test execute real upstream requests: they need the transport
//!    snapshot, the proxy, the OAuth resolve, the execution runtime and the sync
//!    finale. None of that is data-layer state, and every one of those bodies is
//!    hundreds of lines the crate cannot name (the finale returns an app-owned
//!    `Response`, the execution runtime owns its body limits). `finalize_local_sync_report_body`
//!    is the whole pipeline narrowed to the only thing the crate reads — the
//!    JSON body — so `GatewayControlDecision` and `ResponseHeaderContext` never
//!    cross the boundary.
//! 5. **The upstream model catalogue.** `read_codex_management_catalog` and
//!    `store_codex_management_catalog` need a `CodexCatalogRuntime`, which mixes
//!    the data layer with the process's cache timings; `write_upstream_models_cache`
//!    is the blob the runtime reads. Two opaque calls beat forwarding a trait the
//!    crate cannot implement.
//! 6. **Provider CRUD bodies that belong to later waves.**
//!    `build_admin_provider_mapping_preview_payload` reads one provider's
//!    mapping preview (`delete_task`); `build_admin_create_provider_record` and
//!    `build_admin_update_provider_record` are `write/provider/`;
//!    `reconcile_admin_fixed_provider_template_endpoints{,_after_update}` are
//!    `write/provider/template.rs`. Declared here, implemented by the app against
//!    the code it still owns, and plain in-crate calls as waves 3–5 land.
//! 7. **Process memory with an app-owned type.** `get_provider_delete_task` and
//!    `submit_provider_delete_task` read and write
//!    `AppState::provider_delete_tasks`, a `StdMutex<HashMap<..>>` keyed by task
//!    id and valued by the app's `LocalProviderDeleteTaskState`. The crate cannot
//!    name that type, so it names [`AdminProviderDeleteTask`] — the same nine
//!    fields — and the app converts at its `impl`. `submit_provider_delete_task`
//!    stays whole rather than becoming "reserve" + "spawn" because its body
//!    reaches the background task queue, which is `AppState`'s.
//! 8. **Audit attach.** `attach_admin_audit_response` pushes the app's
//!    `AdminAuditEvent` into response extensions; that type never leaves the
//!    binary, so the operation has to. Same shape as `ObservabilityHost`.
//! 9. **Two pure app functions.** `gemini_generate_content_response_has_visible_output`
//!    ("did the provider actually say something") and `parse_catalog_auth_config_json`
//!    (needs the key ring) are single-purpose and live in app modules this wave
//!    may not edit. The first is a decision the crate must not re-derive a second
//!    opinion about; the second is the key ring by definition.
//!
//! # Wave 4a added three, and one of them is temporary
//!
//! `write/` and `strategy/` spelled eleven distinct `state.*` methods. Seven were
//! already here (`read_provider_catalog_providers_by_ids` ×7,
//! `list_provider_catalog_keys_by_provider_ids` ×2,
//! `list_provider_catalog_providers` ×2, `list_provider_catalog_key_page`,
//! `list_provider_catalog_endpoints_by_provider_ids` ×2,
//! `parse_catalog_auth_config_json` ×3, `update_provider_catalog_provider` ×2).
//! Two went to `data()` (`has_provider_catalog_data_reader`,
//! `has_usage_data_reader`+`summarize_provider_usage_since`). Three are new:
//!
//! | method | kind | why not avoided |
//! | --- | --- | --- |
//! | `create_provider_catalog_endpoint` | permanent | data write + routing-cache invalidation + envelope open |
//! | `update_provider_catalog_endpoint` | permanent | as above |
//!
//! Four more were *avoided* by calling leaf functions the crate already owns a
//! route to:
//!
//! * `seal_provider_catalog_key_{api_key,auth_config}` and
//!   `decrypt_provider_catalog_key_{api_key,auth_config}` — three lines each over
//!   `aether_system_config::*_provider_catalog_credential`, so `write::credentials`
//!   passes `provider_ops_secret_key_ring()` to the same leaf functions. This is
//!   wave 3's decision, applied again: no forwarding methods for envelope
//!   arithmetic.
//! * `build_admin_provider_key_response` — `aether_gateway_handler_support::catalog`
//!   plus the ring and the crate's own `safe_model_fetch_error` sanitizer.
//! * `provider_type_enables_format_conversion_by_default` and
//!   `fixed_provider_template` — pure statics in `aether-provider-transport`.
//!
//! Three of the pre-existing group-3 methods also changed *implementation* this
//! wave without changing their signatures: `build_admin_create_provider_record`,
//! `build_admin_update_provider_record` and the two `reconcile_*` are now
//! forwarders into this crate's `write::provider` instead of into app free
//! functions. They stay on the trait because `crud/writes.rs` — wave 1 code this
//! wave may not edit — calls them; a later cleanup can delete the four methods and
//! call `write::provider::…` from `crud/writes.rs` directly.
//!
//! # Wave 4b added 35, and the OAuth flows are why
//!
//! `oauth/` (12,824 lines) and its twin `oauth_quota/` (7,544) spelled 45 distinct
//! `state.*` methods between them, the largest host surface of any wave. Two
//! `data()`/`runtime()` forwards stayed forwards, the seal/open pairs stayed leaf
//! functions, and six `state.*` calls turned out to be pure functions (see wave
//! 4c's note in `oauth_quota`'s docs) — the rest are here:
//!
//! | group | methods | why not `data()` |
//! | --- | --- | --- |
//! | catalogue writes | 12 | the write plus the cache it invalidates; a status CAS that misses still has to drop the transport snapshots |
//! | OAuth state machine | 16 | the two ephemeral stores, the task payloads, the refresh cache and its failure fencing — all sealed with the process key ring under a derived purpose |
//! | whose decision it is | 3 | the account-lock identity derivation, the duplicate check, and the one fire-and-forget spawn |
//! | transport and process | 4 | the `cfg(test)` URL override table, the OAuth executor, the process name and the log redactor |
//!
//! Two of the 35 are **forwarders into this crate**: `find_duplicate_provider_oauth_key`
//! and `acquire_provider_oauth_account_locks` are `oauth::duplicates`'s bodies, and
//! they are on the trait only because `oauth_quota/provisioning.rs` names them as
//! host methods. One is **temporary**: `spawn_provider_oauth_account_state_refresh_after_update`,
//! whose future owns an `AppState`.
//!
//! # Wave 5 added eleven, three of them temporary
//!
//! `endpoint_keys/`, `endpoints_admin/` and `delete_task` spelled 28 distinct
//! `state.*` methods. Twelve of those were already on this trait and three went to
//! `state.data()` (`has_provider_catalog_data_reader` →×13, `..._writer` ×5,
//! `has_global_model_data_reader`, `list_admin_provider_models`,
//! `list_admin_global_models`, `list_public_global_models`). The remaining
//! eleven:
//!
//! | method | kind | why not `data()` |
//! | --- | --- | --- |
//! | `read_provider_catalog_endpoints_by_ids` | permanent | the read opens each endpoint's credential envelope |
//! | `update_provider_catalog_key` | permanent | seal + write + nine routing caches + the orphaned pool-score member |
//! | `delete_provider_catalog_endpoint` | permanent | data write + `invalidate_provider_routing_caches()` |
//! | `delete_provider_catalog_provider` | permanent | as above |
//! | `clear_provider_catalog_key_oauth_invalid_marker` | permanent | marker write + status-snapshot re-sync + transport **and** OAuth runtime caches |
//! | `put_provider_delete_task` | permanent | writes the app's task map; the value is the [`AdminProviderDeleteTask`] mirror |
//! | `build_admin_keys_grouped_by_format_payload` | permanent | the body is `handlers/public/system_modules_helpers/keys_grouped.rs`, shared with the public catalogue |
//! | `set_provider_catalog_key_learned_rpm_limit` | **temporary** | the body is `handlers/admin/request/provider/catalog.rs` (the `request/provider/` tree) |
//! | `perform_model_fetch_for_key` | **temporary** | the body is `model_fetch/runtime.rs`, ~700 lines of fetch/aggregate/cache |
//! | `build_admin_create_provider_endpoint_record` | **temporary** | the body is `handlers/admin/request/provider/builders.rs` |
//! | `build_admin_update_provider_endpoint_record` | **temporary** | as above |
//!
//! Four more were *avoided*, and each is a leaf function the crate already has a
//! route to:
//!
//! * `build_admin_provider_key_response` — the same
//!   `aether_gateway_handler_support::catalog` function `write::keys::payload` calls,
//!   with `provider_ops_secret_key_ring()` and the crate's own
//!   `safe_model_fetch_error` sanitizer. Wave 4a made this decision; wave 5 reuses it.
//! * `decrypt_provider_catalog_key_api_key` — `write::credentials::open_key_api_key`
//!   with the ring, exactly as wave 4a's `write/` does.
//! * `matches_model_mapping_for_models` — `aether_scheduler_core::model::matches_model_mapping`,
//!   the request path's own matcher (the app's wrapper is one line over it).
//! * `ensure_provider_key_pool_scores_for_keys` — the app's body is a loop over
//!   `state.data()` and a pure builder, so it is a crate function
//!   (`endpoint_keys::pool_scores`) rather than a host method. Its only host-shaped
//!   input is the data lane.
//!
//! # Cost
//!
//! 95 methods: 84 before wave 5, plus the eleven above. Each one is another method
//! every host — including a crate-side test host — has to answer, which is why the
//! `data()` forwards above are not here, why wave 2 deleted seven methods rather
//! than growing by twelve, and why wave 3 and wave 5 each avoided one rather than
//! growing by ten.
//!
//! # Wave 6 added six, and deleted none
//!
//! The last piece of the family — `handlers/admin/request/provider/**` plus
//! `provider/routes.rs` — spelled 21 distinct `state.*` methods. Thirteen were
//! already here or went to `state.data()` / `state.runtime()`. The six that are new:
//!
//! | method | kind | why not `data()` / `runtime()` |
//! | --- | --- | --- |
//! | `compare_and_update_provider_catalog_key_adaptive_state` | permanent | a CAS *conflict* still has to drop the runtime-state caches |
//! | `compare_and_update_provider_catalog_key_health_state` | permanent | as above, for the health-routing caches |
//! | `reset_provider_catalog_key_error_count` | permanent | data write + health-routing cache invalidation |
//! | `update_provider_catalog_keys` | permanent | seal each row, write the batch, drop nine routing caches, prune the pool scores of the keys that went inactive |
//! | `perform_model_fetch_for_keys` | **temporary** | the body is `model_fetch/runtime.rs`; one run over a *set* of keys is not N runs of the singular method |
//! | `record_provider_oauth_ephemeral_for_tests` | permanent | the `#[cfg(test)]` echo map, whose gate has to stay in the app |
//!
//! Four more were *avoided*, each because the crate already had a route to the leaf:
//!
//! * `seal_provider_catalog_key_api_key` / `decrypt_provider_catalog_key_api_key` —
//!   [`crate::write::credentials`] with `provider_ops_secret_key_ring()`, the wave-3
//!   decision applied for the third time;
//! * `clear_admin_provider_pool_cooldown` / `reset_admin_provider_pool_cost` —
//!   [`crate::pool::runtime`] functions, which wave 2 moved into this crate already;
//! * `provider_type_is_fixed` — `aether_provider_transport::provider_types`, a pure
//!   static lookup;
//! * `resolve_admin_provider_oauth_operation_proxy_snapshot` and
//!   `resolve_admin_connector_proxy_snapshot` stay *as they were*: their bodies are
//!   the app's proxy-node catalogue and its `state::proxy` vocabulary, and the four
//!   `impl AppState` leaf forwards in `request/provider/transport.rs` had to stay in
//!   the app for the three app modules outside this family that call them.
//!
//! **No temporary method could be deleted this wave.** Each of the four wave-5 ones
//! (and `reset_provider_catalog_key_recovery_state_fenced`, and the wave-4a
//! `rotate_codex_credential_generation`) has its crate-side call site in a directory
//! wave 6 was not allowed to edit — `endpoint_keys/`, `endpoints_admin/`,
//! `pool_admin/`, `oauth_quota/`, `oauth/`, `write/keys/` — so they became
//! *forwarders into this crate* rather than disappearing. The bodies moved; the
//! indirection is the price of the edit boundary, and each such method says so in
//! its own docs.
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
/// `AdminHostCore` is a supertrait: the family holds
/// `AdminAppState<'a, H>` everywhere, and that type is only well-formed for
/// `H: AdminHostCore`. One bound (`H: ProviderHost`) therefore implies both.
///
/// Errors are [`ContractError`]. The app converts once, at its `impl`, with
/// `GatewayError::into_contract_error` — so a `Client { status }` the app
/// produced never comes back as a `500`. The two methods whose app body already
/// returns a user-facing `String` keep it: those `String`s are `400` details, not
/// transport failures.
pub trait ProviderHost: AdminHostCore {
    // ---------------------------------------------------------------------
    // 1. Catalog reads and writes that are not plain data-layer calls
    // ---------------------------------------------------------------------

    /// Read providers by id, opening each one's credential envelope.
    ///
    /// Not `data().list_provider_catalog_providers_by_ids()`: the app's body
    /// seals/opens the stored secrets on the way out, migrating an envelope that
    /// is one key generation behind.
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
    /// Stays separate rather than taking an `Option<&str>` group: the app maps
    /// a data-layer `InvalidInput("routing_group_not_found")` on this one path
    /// to a `404` with a user-facing message, which `data()` would flatten to a
    /// `500`.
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
    /// A trait method rather than a `data()` call plus a re-implemented
    /// predicate: the app's `build_admin_provider_model_create_record` and
    /// `..._update_record` consult exactly this check before writing, and two
    /// copies of "is this model name free" would be two answers.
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
    // 3. Provider views and writes owned by the submodules that have not moved
    //
    // `summary/` and `pool/` landed in wave 2, so their five view builders are
    // now plain functions in this crate. What is left belongs to `write/`,
    // `pool_admin/` and `delete_task`, which follow as waves 3-5.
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
    // 3b. Wave 4a: the two endpoint writes behind the template reconciler
    // ---------------------------------------------------------------------

    /// Insert one generated endpoint and invalidate the routing caches.
    ///
    /// The same shape as `create_provider_catalog_provider`: a `data()` write,
    /// `invalidate_provider_routing_caches()` when it landed, and the stored
    /// envelope opened on the way back. `data()` cannot express the middle step,
    /// and a reconciler that forgot it would serve a stale endpoint list until
    /// some unrelated write dropped the caches.
    fn create_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint: &'a StoredProviderCatalogEndpoint,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    /// As above, for an update.
    ///
    /// The reconciler only calls this when the row actually changed (`updated !=
    /// *existing_endpoint`), so the cache invalidation here is not wasted work on
    /// a no-op reconcile — which is what the maintenance worker's periodic pass
    /// is, for every provider that is already in step.
    fn update_provider_catalog_endpoint<'a>(
        &'a self,
        endpoint: &'a StoredProviderCatalogEndpoint,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3c. Wave 4a: one function that is *temporarily* a capability
    // ---------------------------------------------------------------------

    // ---------------------------------------------------------------------
    // 4. Catalogue rows whose reads rewrite or decrypt
    // ---------------------------------------------------------------------

    /// Every provider, each credential envelope opened.
    ///
    /// Not `data().list_provider_catalog_providers()`: the app opens (and, when
    /// one generation behind, re-seals) each row's secrets on the way out, which
    /// is what makes `proxy` and `config` renderable.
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
    /// `data().find_provider_quota_by_provider_id()` would be the same row, but
    /// the summary page asks for it once per provider on every render; the cache
    /// is what keeps a `page_size=20` dashboard from 20 queries a second.
    fn read_provider_quota_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProviderQuotaSnapshot>, ContractError>> + Send + 'a;

    /// Parse one key's stored `encrypted_auth_config` with the process key ring.
    ///
    /// Synchronous and fallible-by-`None`, exactly as the app's key ring is: a
    /// key with no auth config, or one that will not open, has no plan/tier to
    /// report and nothing to log.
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
    /// adapters want `Header`, the Kiro adapter wants `Kiro`, and the crate splits
    /// the two itself.
    fn resolve_local_oauth_request_auth<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<LocalResolvedOAuthRequestAuth>, ContractError>> + Send + 'a;

    /// Re-read the Antigravity project id and attach it to the transport.
    ///
    /// `None` when the transport is not Antigravity or the metadata could not be
    /// hydrated; the caller then reports the same "auth unsupported" it would
    /// have reported without asking.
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
    /// One call rather than the three `ModelFetchTransportRuntime` capabilities:
    /// the runtime that answers them is `AppState` (it needs the proxy resolver,
    /// the OAuth resolver and the body-limited execution), and forwarding a trait
    /// this crate cannot implement would be three methods every host answers for
    /// a single call site. `Err` is already the redacted string the fetch
    /// produced, which is what the probe shows.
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
    /// The write alone is a `data()` call; the cache invalidation is not, and a
    /// probe that updated metadata without dropping the caches would keep
    /// serving the pre-probe plan/tier.
    fn upsert_provider_catalog_key_upstream_metadata_namespace<'a>(
        &'a self,
        key_id: &'a str,
        namespace: &'a str,
        value: &'a Value,
        updated_at: Option<u64>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Persist one request-candidate row, through the process's candidate queue.
    ///
    /// The queue (and its fallback to the repository) is `AppState`'s; the row is
    /// the same one a live request would write, which is what puts an admin model
    /// test in the console's trace view.
    fn upsert_request_candidate<'a>(
        &'a self,
        record: UpsertRequestCandidateRecord,
    ) -> impl Future<Output = Result<Option<StoredRequestCandidate>, ContractError>> + Send + 'a;

    /// Finalize one synthetic sync report into its JSON body.
    ///
    /// `provider_api_format` is the only value the app needs that the report does
    /// not carry: it builds the synthetic `GatewayControlDecision`. Everything
    /// else — the report kind, the context, the body — is already in `report`.
    /// The crate gets the parsed body back, never the app's
    /// `LocalCoreSyncFinalizeOutcome` or its `Response`.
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
    /// `Some(task_id)` may be an *existing* task for the same provider — the
    /// host reserves one active delete per provider — so callers must not assume
    /// the id belongs to the request that just asked.
    fn submit_provider_delete_task<'a>(
        &'a self,
        provider_id: &'a str,
        created_by: Option<&'a str>,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 7. Audit attach
    // ---------------------------------------------------------------------

    /// Tag `response` with an admin audit event the middleware drains later.
    ///
    /// The event type is the app's, so this cannot be a value the crate builds.
    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body>;

    // ---------------------------------------------------------------------
    // 8. Wave 3: catalogue rows whose reads decrypt, and one write that
    //    invalidates. Same argument as group 4; split out so the wave that
    //    added them stays legible.
    // ---------------------------------------------------------------------

    /// One page of a provider's keys, each credential envelope opened.
    ///
    /// The team-aware version of `list_provider_catalog_keys_by_provider_ids`:
    /// the pool's key list pages in the data layer when neither a status filter
    /// nor a score sort is in play, and `data().list_provider_catalog_key_page`
    /// would hand back ciphertext where the payload expects plaintext.
    fn list_provider_catalog_key_page<'a>(
        &'a self,
        query: &'a ProviderCatalogKeyListQuery,
    ) -> impl Future<Output = Result<StoredProviderCatalogKeyPage, ContractError>> + Send + 'a;

    /// Keys by id, each credential envelope opened.
    ///
    /// The pool's score list renders a key summary per score row and only knows
    /// the member ids; `read_provider_catalog_keys_by_ids` is that read plus the
    /// same opening step, so `data()` cannot answer it.
    fn read_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// Swap a provider's `config` iff it still holds `expected_config`.
    ///
    /// A `data()` call plus `invalidate_provider_routing_caches()` when the swap
    /// lands. Provider Ops saves, deletes and credential migrations all go
    /// through this; leaving the invalidation to each caller would let one of
    /// them serve the pre-save config until some unrelated write dropped it.
    fn compare_and_swap_provider_catalog_provider_config<'a>(
        &'a self,
        update: &'a ProviderCatalogProviderConfigCasUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// The proxy an admin connector config resolves to.
    ///
    /// Reads the process's proxy-node catalogue and its unavailable-snapshot
    /// vocabulary, so it is not a value the crate can build from
    /// `connector_config` alone. `None` means "no proxy"; an unreachable node
    /// comes back as an unavailable snapshot, exactly as the request path sees
    /// it.
    fn resolve_admin_connector_proxy_snapshot<'a>(
        &'a self,
        connector_config: Option<&'a Map<String, Value>>,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a;

    /// The process key ring: every sealed envelope in this process uses it.
    ///
    /// A `&dyn SecretKeyRing` rather than seal/open wrappers: the envelope
    /// arithmetic (`aether_system_config::provider_ops_credential`,
    /// `aether_system_config::provider_catalog_credential`) is a leaf function that
    /// takes the ring, and handing over the ring keeps one implementation of it
    /// instead of two forwarding methods. `Send + Sync` is on the ring itself, so a
    /// `?Sized` host can still hand one out.
    ///
    /// Named for its first caller (wave 3's Provider Ops credential). Wave 4a's
    /// `write::credentials` uses the same ring to seal and open provider-catalog
    /// credentials; the app answers both with `self`, the one
    /// `impl SecretKeyRing for AppState`.
    fn provider_ops_secret_key_ring(&self) -> &dyn SecretKeyRing;

    // ---------------------------------------------------------------------
    // 9. Wave 3: the pool batch mutations whose bodies are wave 5's
    // ---------------------------------------------------------------------

    /// Import a key batch: infer api formats, dedupe, seal, insert.
    ///
    /// The body lives in `handlers/admin/request/provider/tasks.rs` (the
    /// `request/provider/` tree, wave 5), so the crate asks for the rendered
    /// response rather than re-deriving an ordering it cannot see: the loop reads
    /// the endpoint list, the existing keys, their *decrypted* API keys and the
    /// key ring, and reports per-item failures.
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
    /// The heaviest of the four: it reaches `write/keys/` (wave 4) for the patch
    /// builder and the model-fetch decision, which is why it is not in this wave.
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
    // 9b. Wave 4b: the provider-OAuth transport and its URL overrides
    // ---------------------------------------------------------------------

    /// The token URL one OAuth operation uses, with this process's override.
    ///
    /// `default_token_url` is the adapter's built-in endpoint. The override map is
    /// `#[cfg(test)]`-only today — the integration tests point the Kiro, xAI and
    /// Antigravity flows at a loopback server — which is exactly why this is a host
    /// method rather than a crate table: the gate has to stay in the app.
    fn provider_oauth_token_url(&self, provider_type: &str, default_token_url: &str) -> String;

    /// Run one OAuth HTTP request through the process's OAuth transport.
    ///
    /// A bare `reqwest` call cannot stand in: a token request must honour the
    /// resolved proxy, the transport profile, the scoped body limits, the
    /// retry/failover rules and the execution telemetry, all of which belong to
    /// this process's execution pipeline. `Err` is the redacted `String` the
    /// transport reported; the four call sites either discard it (`.ok()?`) or
    /// replace it with a sentence of their own.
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
    // 10. Wave 4b: catalogue writes that also drop a cache
    //
    // Every one of these is a data write plus a decision the data layer cannot
    // make: which caches the write invalidates, which pool-score members it
    // orphans, or whether the row still holds the credential the caller
    // planned against. See the wave-4b note at the end of these docs.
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
    /// The app protects the row's credential fields before the write and
    /// invalidates the routing caches afterwards; `data()` would need both steps
    /// repeated by every caller (the admin key patch and the OAuth provisioning
    /// path are the two).
    fn compare_and_update_provider_catalog_key_admin_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyAdminCasUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Delete one key, its pool-score member, and the routing caches.
    ///
    /// Three steps in one: the pool keeps a score row per key, and a key that is
    /// gone must not keep contributing a score, so "delete" here can never be
    /// just the row.
    fn delete_provider_catalog_key<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// CAS-delete a key's OAuth credential, then its pool-score member and caches.
    ///
    /// The Codex probe deletes a credential it proved unusable; the delete is
    /// fenced on the credential it saw, because a refresh may have replaced it in
    /// the meantime and that newer credential must survive.
    fn compare_and_delete_provider_catalog_key_oauth_credential<'a>(
        &'a self,
        delete: &'a ProviderCatalogKeyOAuthCredentialCasDelete,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Remove the catalogue rows a delete referenced, and their pool scores.
    ///
    /// `endpoint_ids` and `key_ids` are the rows being removed; the app also
    /// deletes the per-key pool-score members, which the data layer's own
    /// cleanup does not know about.
    fn cleanup_deleted_provider_catalog_refs<'a>(
        &'a self,
        provider_id: &'a str,
        provider_deleted: bool,
        endpoint_ids: &'a [String],
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<(), ContractError>> + Send + 'a;

    /// Write one `upstream_metadata` namespace under a CAS expectation.
    ///
    /// The transport snapshots are invalidated *even when the CAS misses*: the
    /// caller's retry has to re-read the metadata it just lost the race on, and a
    /// stale snapshot would make it retry against the same value forever.
    fn update_provider_catalog_key_runtime_metadata<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyRuntimeMetadataUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Apply one OAuth-runtime CAS update to a key, fenced on its credential.
    ///
    /// The heaviest write in the family: it validates both envelopes against the
    /// incoming ciphertext, refuses an incomplete credential fence, writes, then
    /// invalidates the transport snapshot cache. `Ok(false)` is a CAS miss — the
    /// credential changed under the caller — which the OAuth `complete` route
    /// reports as "授权期间 Key 认证信息已变更" and the quota probe retries.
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
    /// Clears the transport snapshot cache rather than the routing caches: these
    /// fields are read by the request path's credential resolution, not by
    /// routing.
    fn update_provider_catalog_key_oauth_runtime_state<'a>(
        &'a self,
        key_id: &'a str,
        oauth_invalid_at: Option<DateTime<Utc>>,
        oauth_invalid_reason: Option<&'a str>,
        updated_at: Option<DateTime<Utc>>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Reset one key's recovery state, fenced on the `auth_config` the caller wrote.
    ///
    /// `Ok(None)` means the fence moved (another writer replaced the credential),
    /// which the OAuth flows report as "the key changed during authorization"
    /// rather than as a failure.
    fn reset_provider_catalog_key_recovery_state_fenced<'a>(
        &'a self,
        key_id: &'a str,
        expected_encrypted_auth_config: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// The strong-consistency key read, with envelopes opened.
    ///
    /// Not `read_provider_catalog_keys_by_ids`: the quota probe's fencing loop
    /// must see a row another process just committed, and a read-through cache
    /// would answer with the one it replaced.
    fn list_provider_catalog_keys_by_ids_strong<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// The credential identity a transport was planned against, if it still holds.
    ///
    /// Re-reads the key at `transport.key.id`, verifies its `auth_config` still
    /// says what the transport resolved, and answers with the ciphertext plus the
    /// credential identity. Every quota write that also touches OAuth state is
    /// fenced on this value, so a refresh that started against credential A can
    /// never land on credential B that replaced it in flight.
    ///
    /// The value is [`ProviderOAuthCredentialFence`], a mirror of the app's own
    /// type; the app converts at its `impl`.
    fn capture_provider_transport_credential_fence<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<ProviderOAuthCredentialFence>, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 11. Wave 4b: the OAuth state machine
    //
    // The stored-nonce and device-session records, the batch workers' task
    // payloads, the refresh cache and its failure fencing. Every one of them
    // seals with the process key ring and stores under a purpose-derived runtime
    // key, which is why none is a `data()` call.
    // ---------------------------------------------------------------------

    /// Store one authorization record and answer with its nonce.
    ///
    /// The app generates the nonce and the record's `created_at`, validates the
    /// result, seals it, and writes it to the runtime KV with the OAuth-state TTL.
    /// `Err` is `SERVICE_UNAVAILABLE` in practice: "provider oauth redis
    /// unavailable" is the sentence the route renders.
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
    /// `complete` peeks first and consumes second: the two reads must agree, which
    /// is how a double-submitted callback is rejected. An invalid or unopenable
    /// record is a `Client { status: 400 }` so the route can tell "expired" from
    /// "the store is down".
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
    /// `None` covers "not found", "belongs to another provider" and "the record
    /// will not open" — the three are one answer to the status route ("任务不存在
    /// 或已过期"), and the app is the only place that can tell them apart.
    fn read_provider_oauth_batch_task_payload<'a>(
        &'a self,
        provider_id: &'a str,
        task_id: &'a str,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send + 'a;

    /// Store one device-authorization session with its TTL.
    ///
    /// `Err` is a rendered `Response<Body>`: the app answers `400` for an invalid
    /// session and `503` for an unavailable store, and the device routes return it
    /// unchanged.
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
    /// Unlike the two above this answers `Ok` even for `authorization_pending` and
    /// friends: the payload's own `_error` flag is part of the poll result, and the
    /// route branches on the OAuth error code inside it.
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
    /// `temporary_proxy_node_id` is the operator's per-request choice;
    /// `configured_proxies` is the fallback chain (endpoint, then provider). The
    /// resolver owns the precedence and the unavailable-snapshot vocabulary, so a
    /// crate-side copy would be a second answer to "which proxy did this use".
    fn resolve_admin_provider_oauth_operation_proxy_snapshot<'a>(
        &'a self,
        temporary_proxy_node_id: Option<&'a str>,
        configured_proxies: &'a [Option<&'a Value>],
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a;

    /// One credential-scoped transport snapshot, bypassing the snapshot cache.
    ///
    /// The OAuth flows read the transport immediately after writing a credential,
    /// so the cached snapshot is exactly the one that must not be used. Unlike
    /// `read_provider_transport_snapshot` this does not apply the global
    /// format-conversion override: a freshly written credential has to be seen as
    /// stored.
    fn read_provider_transport_snapshot_uncached<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a;

    /// Force one OAuth refresh now, through the process's refresh pipeline.
    ///
    /// Takes the distributed refresh lease, re-reads the credential, refreshes,
    /// persists and releases. `None` means "the refresh did not run" (another
    /// process held the lease and produced the same result), which the manual
    /// refresh route reports as `400` rather than as a failure.
    ///
    /// `Err` is [`LocalOAuthRefreshError`] — the app's own vocabulary of "upstream
    /// said 401 with this body" versus "the transport failed" — because the route
    /// distinguishes them (a 400/401/403 triggers the auto-remove decision).
    fn force_local_oauth_refresh_entry<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Result<Option<CachedOAuthEntry>, LocalOAuthRefreshError>> + Send + 'a;

    /// Record that one key's refresh failed, fence-first.
    ///
    /// Returns whether the key was **auto-removed**: an OAuth credential that the
    /// provider has proven unusable is dropped rather than left to fail every
    /// request. `access_token_invalid_proven` says whether the failure proves the
    /// *access* token dead too, or only the refresh token.
    fn persist_local_oauth_refresh_failure_state<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
        status_code: u16,
        body_excerpt: &'a str,
        access_token_invalid_proven: bool,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Drop one key's cached refresh entry.
    ///
    /// Called after every credential write: the cache holds the *resolved* auth of
    /// the previous credential, and a key that kept serving it would send requests
    /// with a token the operator just replaced.
    fn invalidate_local_oauth_refresh_entry<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = bool> + Send + 'a;

    /// Which proxy source a transport resolved to, as the request path names it.
    ///
    /// `Option<&'static str>` is the vocabulary the request path logs
    /// (`"key"`, `"endpoint"`, `"provider"`, …); a crate-side enum would be a
    /// second spelling of the same three words.
    fn resolve_transport_proxy_source<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<&'static str>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 12. Wave 4b: whose decision it is that an account is busy
    // ---------------------------------------------------------------------

    /// Take the distributed account locks this provider family owns.
    ///
    /// `codex` takes one lock per identity facet (account id, account+user,
    /// account+email, user, email), `claude_code` one per account, and every other
    /// fixed type none. Returns the leases to release with
    /// [`release_provider_oauth_account_locks`](crate::oauth::duplicates::release_provider_oauth_account_locks).
    ///
    /// The *identity derivation* is the reason this is one method: two answers to
    /// "which account does this key belong to" would let two processes take two
    /// different locks and both write the same account.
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
    /// Three outcomes: `Ok(None)` (no match — insert), `Ok(Some(key))` (a
    /// *replaceable* row — update it instead), `Err(detail)` (a live row — the
    /// handler renders `detail` as a conflict naming the account). `detail` is a
    /// user-facing `400`/`409` body, so it crosses verbatim.
    fn find_duplicate_provider_oauth_key<'a>(
        &'a self,
        provider_id: &'a str,
        auth_config: &'a Map<String, Value>,
        exclude_key_id: Option<&'a str>,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, String>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 13. Wave 4b: the one temporary capability of `oauth_quota`
    // ---------------------------------------------------------------------

    /// Fire and forget: refresh one account's state after a credential write.
    ///
    /// ---------------------------------------------------------------------
    /// TEMPORARY — the wave that moves `oauth/runtime.rs` into this crate deletes
    /// this method.
    /// ---------------------------------------------------------------------
    ///
    /// The body is `spawn_fire_and_forget(task_key, async move { … })` over an
    /// owned `AppState`, and the future has to outlive the request that started
    /// it. A crate function cannot write that future (it cannot name `AppState`),
    /// so the app keeps the spawn and `oauth_quota::provisioning` reaches it here.
    ///
    /// It is not `Sized`-free: the host is cloned into the task, which is why
    /// [`ProviderOAuthHost`](crate::oauth::ProviderOAuthHost) requires `Clone`.
    fn spawn_provider_oauth_account_state_refresh_after_update(
        &self,
        provider: StoredProviderCatalogProvider,
        key_id: String,
        proxy_override: Option<ProxySnapshot>,
    );

    // ---------------------------------------------------------------------
    // 14. Wave 4b: process identity and log redaction
    //
    // The same two methods `AdminSystemHost` carries. Both are one-liners in the
    // app and neither is data-layer or runtime state.
    // ---------------------------------------------------------------------

    /// The name this process writes into run rows.
    fn local_instance_id(&self) -> &str;

    /// Redact a `Debug` rendering before it reaches `tracing`.
    ///
    /// The device-poll lease logs three runtime-state errors, two of them from
    /// `Drop`. The gateway's redactor is a pair of compiled patterns plus a byte
    /// cutoff that lives with the rest of its logging policy, so the family asks
    /// for it rather than carrying a second copy.
    fn redact_error_debug(&self, error: &dyn std::fmt::Debug) -> String;

    // ---------------------------------------------------------------------
    // 15. Wave 5: endpoints, key edits and the delete-task map
    //
    // The endpoint family's six permanent capabilities, one view builder whose body
    // is the public catalogue's, and the four *temporary* ones the trees that have
    // not moved still own. See the wave-5 note at the end of these docs.
    // ---------------------------------------------------------------------

    /// Endpoints by id, each credential envelope opened.
    ///
    /// Not `data().list_provider_catalog_endpoints_by_ids()`: the app opens (and,
    /// when one generation behind, re-seals) each row's secrets on the way out, which
    /// is what makes `header_rules` and `config` renderable. The detail and reveal
    /// routes read one row through this, and both would otherwise show ciphertext.
    fn read_provider_catalog_endpoints_by_ids<'a>(
        &'a self,
        endpoint_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, ContractError>> + Send + 'a;

    /// Replace one key: seal it, write it, drop the caches, prune its score.
    ///
    /// The endpoint delete uses it to strip a format out of the keys that named the
    /// deleted endpoint. Three steps and none of them is optional: the `api_formats`
    /// list is the effective set the scheduler reads, a key that went inactive must
    /// stop contributing a pool score, and both live outside the row being written.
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
    /// The last step of the background delete task. `false` means the row was already
    /// gone (another process finished first), which the task reports as `failed`
    /// rather than as a delete that did not happen.
    fn delete_provider_catalog_provider<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Clear one key's OAuth-invalid marker, re-syncing the two caches it touched.
    ///
    /// Clears `oauth_invalid_at` / `oauth_invalid_reason`, re-derives the key's
    /// `status_snapshot` from the cleared row, invalidates the transport runtime state
    /// and then patches the OAuth status projection. Four writes and two caches whose
    /// order matters — the cache invalidation has to happen before the follow-up patch
    /// so an error path cannot leave an invalid transport resolution behind.
    fn clear_provider_catalog_key_oauth_invalid_marker<'a>(
        &'a self,
        key_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// Store (or overwrite) one provider-delete task in the process's task map.
    ///
    /// The write half of [`get_provider_delete_task`](Self::get_provider_delete_task);
    /// the runner calls it after every stage so the polling route can render a
    /// percentage. `task` is the crate's [`AdminProviderDeleteTask`] mirror, converted
    /// at the app's `impl`.
    fn put_provider_delete_task(&self, task: &AdminProviderDeleteTask);

    /// The console's "keys grouped by api format" matrix.
    ///
    /// The body is `handlers/public/system_modules_helpers/keys_grouped.rs`, which the
    /// public catalogue also renders. Two copies would let the admin view and the
    /// public view disagree about which keys exist, so the admin route asks for the
    /// payload rather than rebuilding it.
    fn build_admin_keys_grouped_by_format_payload<'a>(
        &'a self,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    /// Set one key's `learned_rpm_limit` under a CAS on the adaptive state.
    ///
    /// A **forwarder into this crate** since wave 6: the body (the four-attempt CAS
    /// loop over the key's adaptive state) is
    /// [`crate::request::catalog::set_provider_catalog_key_learned_rpm_limit`]. It is
    /// still on the trait because `endpoint_keys::mutations::update` and the app's
    /// `request/system/import.rs` name it as a host method, and neither file was part
    /// of wave 6.
    ///
    /// Not a plain write: the admin patch is not allowed to reset the adaptive state a
    /// live request path is maintaining, so the body re-reads the row, compares the
    /// whole [`ProviderCatalogKeyAdaptiveState`] and retries the CAS four times before
    /// answering `Ok(None)`.
    ///
    /// [`ProviderCatalogKeyAdaptiveState`]: aether_data_contracts::repository::provider_catalog::ProviderCatalogKeyAdaptiveState
    fn set_provider_catalog_key_learned_rpm_limit<'a>(
        &'a self,
        key_id: &'a str,
        learned_rpm_limit: Option<u32>,
        updated_at: Option<DateTime<Utc>>,
    ) -> impl Future<Output = Result<Option<StoredProviderCatalogKey>, ContractError>> + Send + 'a;

    /// ---------------------------------------------------------------------
    /// TEMPORARY — the wave that moves `model_fetch/runtime.rs` deletes this.
    /// ---------------------------------------------------------------------
    ///
    /// Run `aether-model-fetch`'s fetch for one key, synchronously.
    ///
    /// The key routes call it when a create or a patch turned `auto_fetch_models` on
    /// (or changed the model filters): the console's contract is that a saved key has
    /// its models, so a fetch that yields nothing fails the request with the upstream's
    /// own error. The whole [`ModelFetchRunSummary`] crosses, not just `succeeded`,
    /// because the batch patch reports all four counters.
    fn perform_model_fetch_for_key<'a>(
        &'a self,
        provider_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<ModelFetchRunSummary, ContractError>> + Send + 'a;

    /// ---------------------------------------------------------------------
    /// TEMPORARY — the wave that moves `model_fetch/runtime.rs` deletes this too.
    /// ---------------------------------------------------------------------
    ///
    /// The same fetch for a whole set of keys, in one run.
    ///
    /// `request::tasks`'s batch patch needs it: the console answers
    /// `{requested, attempted, succeeded, failed, skipped}` for the keys whose model
    /// filters it just changed, and one run over the set is not the same thing as N
    /// runs of [`perform_model_fetch_for_key`](Self::perform_model_fetch_for_key) —
    /// the set form fetches each key's catalogue once and aggregates.
    ///
    /// Both methods go away together, when `model_fetch/` moves: the app's singular
    /// entry point is already `perform_model_fetch_for_keys(state, provider, {key})`.
    fn perform_model_fetch_for_keys<'a>(
        &'a self,
        provider_id: &'a str,
        key_ids: &'a BTreeSet<String>,
    ) -> impl Future<Output = Result<ModelFetchRunSummary, ContractError>> + Send + 'a;

    /// Validate one create request into a stored endpoint record.
    ///
    /// A **forwarder into this crate** since wave 6: the body is
    /// [`crate::request::builders::build_admin_create_provider_endpoint_record`]. It
    /// is still on the trait because `endpoints_admin::create` names it and that file
    /// was not part of wave 6.
    ///
    /// `Err` is the user-facing `400` detail (an `api_format` mismatch, a fixed-type
    /// provider refusing a hand-written endpoint, a bad `max_retries`, an invalid base
    /// URL, an Anthropic compatibility profile that will not parse). The route renders
    /// it verbatim, so it keeps its `String` type.
    fn build_admin_create_provider_endpoint_record<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        payload: AdminProviderEndpointCreateRequest,
    ) -> impl Future<Output = Result<StoredProviderCatalogEndpoint, String>> + Send + 'a;

    /// As above, for an update patch.
    ///
    /// Applies the field-presence map, re-normalizes the base URL, re-validates the
    /// stream policy and the Anthropic profile when `config` moved, and keeps the
    /// fixed-type provider's override ledger in step.
    ///
    /// A **forwarder into this crate** since wave 6, for the same reason:
    /// [`crate::request::builders::build_admin_update_provider_endpoint_record`].
    fn build_admin_update_provider_endpoint_record<'a>(
        &'a self,
        provider: &'a StoredProviderCatalogProvider,
        existing_endpoint: &'a StoredProviderCatalogEndpoint,
        patch: AdminProviderEndpointUpdatePatch,
    ) -> impl Future<Output = Result<StoredProviderCatalogEndpoint, String>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 16. Wave 6: the four key-state writes the request side owns, the batch
    //     fetch, and one `cfg(test)` echo
    //
    // Six capabilities and no more. Everything else `request/` touches is already
    // above, is `state.data()` / `state.runtime()`, or is a leaf function in a
    // support crate. See the wave-6 note at the end of these docs.
    // ---------------------------------------------------------------------

    /// CAS one key's adaptive state, then drop the caches that read it.
    ///
    /// Not `data().compare_and_update_provider_catalog_key_adaptive_state()`: a CAS
    /// *conflict* is the interesting case, and the app invalidates the runtime-state
    /// caches on both outcomes, because a conflict means some other process changed
    /// the row this one is about to re-read. A caller that skipped the invalidation
    /// would retry against its own stale snapshot and never converge.
    fn compare_and_update_provider_catalog_key_adaptive_state<'a>(
        &'a self,
        update: &'a ProviderCatalogKeyAdaptiveStateUpdate,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    /// CAS one key's health snapshot, then drop the health-routing caches.
    ///
    /// The same argument as the adaptive CAS: the invalidation is unconditional and
    /// covers the conflict path, which is where the retry in
    /// [`crate::request::catalog::reset_provider_catalog_key_recovery_state_fenced`]
    /// gets its fresh snapshot from.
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
    /// The `plural` sibling of
    /// [`update_provider_catalog_key`](Self::update_provider_catalog_key), and it
    /// exists for the same reason: a write the caller cannot see invalidates nine
    /// routing caches, and any key that went inactive must stop contributing a pool
    /// score. Sealing one row at a time in the crate would leave the ordering to the
    /// caller, and the batch patch writes ten of them per request.
    fn update_provider_catalog_keys<'a>(
        &'a self,
        keys: &'a [StoredProviderCatalogKey],
    ) -> impl Future<Output = Result<Option<Vec<StoredProviderCatalogKey>>, ContractError>> + Send + 'a;

    /// Echo one sealed ephemeral payload into the process's `cfg(test)` sight-glass.
    ///
    /// The three `AppState::save_provider_oauth_*_for_tests` hooks exist so the app's
    /// own unit tests can assert what a route wrote without a Redis round-trip; each
    /// is `#[cfg(test)]`-empty and returns `false` in a production build. The gate has
    /// to stay in the app (a crate cannot know how this binary is compiled), which is
    /// why this is a host method — the same arrangement as
    /// [`provider_oauth_token_url`](Self::provider_oauth_token_url).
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
/// The app keeps the authoritative type (`LocalProviderDeleteTaskState`, in
/// `apps/aether-gateway/src/state/types.rs`) because three of its own modules
/// write it outside this family: the background task runtime reserves and
/// advances it, and its test suite seeds it directly. This is the field-for-field
/// mirror the family needs to render
/// `crud::delete_task`'s terminal-state payload, and the app's
/// [`ProviderHost`] impl is the only place the two meet.
///
/// `status` is the app's string vocabulary (`pending` / `running` / `completed` /
/// `failed`); the terminal-state audit decision keys off it, so the field is
/// carried verbatim rather than parsed into an enum here.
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
