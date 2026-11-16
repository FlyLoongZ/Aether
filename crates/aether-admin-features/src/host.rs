//! The capabilities this family needs from the process it runs in.
//!
//! # The rule this file applies
//!
//! "Anything a handler can reach through [`AdminHostCore::data`] or
//! [`AdminHostCore::runtime`] does **not** go on this trait." Applied to the
//! 2,016 lines of `handlers/admin/features/`, that rule deletes 17 of the 31
//! host contacts outright: every `has_*_data_reader/writer`, every `list_*` /
//! `summarize_*` / `find_*` whose app body was one
//! `self.data.<same name>(..).await.map_err(..)` line, and the background-task
//! cancel _signal_, which the app writes with `runtime_state.kv_set`.
//!
//! Seven more were never ports at all: they are the pure leaves of
//! `aether-provider-transport` that
//! `handlers/admin/request/provider/transport.rs` re-exposed on `AppState` for
//! callers that could not name the crate. Those calls now name
//! `aether_provider_transport::…` and the trait never learns them. The last
//! non-port, `store_local_gemini_file_mapping`, was a one-line forward into
//! `crate::orchestration`; its body is `crate::mapping` now.
//!
//! # What remains, in four groups
//!
//! 1. **One transport snapshot, resolved the way the request path resolves it.**
//!    `read_provider_transport_snapshot` is not
//!    `data().read_provider_transport_snapshot()`: the data layer's lookalike is
//!    the *uncached* read with no global-format-conversion override (it is
//!    `#[allow(dead_code)]` in `aether-gateway-data`), while the app's version
//!    goes through `provider_transport_snapshot_cache`, opens the key's envelope
//!    with the process key ring, and applies the `enable_format_conversion`
//!    override the rest of the gateway sees. Two resolvers would be two answers
//!    to "which transport does this key use", which is the error class the
//!    earlier waves kept deleting.
//! 2. **One proxy resolution.** `resolve_transport_proxy_snapshot` walks the
//!    proxy-node catalogue, decrypts a node password and falls back to the
//!    system proxy; it is the same capability `ProviderHost` already carries.
//!    The similarly named `aether_provider_transport::resolve_transport_proxy_snapshot`
//!    is a different function: it only re-shapes the raw proxy value already in
//!    the snapshot, and cannot resolve a `node_id`.
//! 3. **One execution.** `execute_execution_runtime_sync_plan` runs the plan
//!    against this process's configured execution runtime and is what makes the
//!    upload work at all; nothing below the app can name that runtime.
//! 4. **Two operations whose shaping another subsystem owns.**
//!    `submit_provider_delete_task` reserves a `LocalProviderDeleteTaskState`,
//!    writes the run journal and spawns a worker holding an owned `AppState` — a
//!    crate function cannot write that future. `attach_admin_audit_response`
//!    inserts the app's own `AdminAuditEvent` into the response extensions; the
//!    type never leaves the binary.
//!
//! # Why `BackgroundTaskJournal` is a supertrait
//!
//! The `cancel` route appends one history event with
//! `aether_task_runtime::append_event_with_logging`, which takes
//! `&(impl BackgroundTaskJournal + ?Sized)`. `AppState` already implements that
//! trait (`apps/aether-gateway/src/task_runtime/journal.rs`), so the seam exists
//! and the alternative — a sixth method that re-exposes one call through it —
//! would be a port with one implementation. Making it a supertrait means
//! `H: FeaturesHost` implies the journal, exactly like `AdminHostCore`.
//!
//! # Cost
//!
//! Five methods. Each one is another method every host — including a crate-side
//! test host — has to answer. That is the measured price of moving this family
//! below the app.

use std::future::Future;

use aether_admin_api::AdminHostCore;
use aether_contracts::{ContractError, ExecutionPlan, ExecutionResult, ProxySnapshot};
use aether_provider_transport::GatewayProviderTransportSnapshot;
use aether_task_runtime::BackgroundTaskJournal;
use axum::body::Body;
use axum::response::Response;

/// A data-layer failure, in the contract's vocabulary.
///
/// Re-exported from `aether-admin-observability` rather than copied: every
/// extracted family has to flatten a `DataLayerError` the same way, and two
/// copies would be two opinions about what a data error means. The function
/// renders the data layer's text into `ContractError::Internal`, which is what
/// the app wrote at each of these call sites before the move.
pub use aether_admin_observability::host::data_layer_error;

/// What `features` cannot get from `AdminHostCore::data()`,
/// `AdminHostCore::runtime()` or `aether-provider-transport`.
///
/// `AdminHostCore` and `BackgroundTaskJournal` are supertraits: the family holds
/// `AdminAppState<'a, H>` everywhere, and that type is only well-formed for
/// `H: AdminHostCore`. Making the relationship explicit means one bound
/// (`H: FeaturesHost`) implies all three, instead of three bounds that can drift.
///
/// Errors are [`ContractError`]. The app converts once, at its `impl`, with
/// `GatewayError::into_contract_error` — the variant is preserved, so a
/// `Client { status }` the app produced never comes back as a 500.
pub trait FeaturesHost: AdminHostCore + BackgroundTaskJournal {
    /// The one credential-scoped transport snapshot this process is using.
    ///
    /// Cached, envelope-opened, and carrying the global format-conversion
    /// override — see the module docs for why `data()`'s lookalike is not the
    /// same answer. `Ok(None)` means the provider, endpoint or key row is gone,
    /// which the upload reports per key as "无法读取 Key 传输配置".
    fn read_provider_transport_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a;

    /// The proxy one request through `transport` must use.
    ///
    /// `None` and an `unavailable` snapshot are different answers and both are
    /// rendered into the execution plan, so the resolver decides — a crate-side
    /// copy would have to re-derive the precedence between the key, endpoint,
    /// provider and system proxies and re-open a node password to do it.
    fn resolve_transport_proxy_snapshot<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a;

    /// Run one plan against this process's execution runtime, synchronously.
    ///
    /// The Gemini-files upload builds an `ExecutionPlan` here and hands it over;
    /// the runtime URL, the transport backend and the retry policy are all
    /// process configuration.
    fn execute_execution_runtime_sync_plan<'a>(
        &'a self,
        trace_id: Option<&'a str>,
        plan: &'a ExecutionPlan,
    ) -> impl Future<Output = Result<ExecutionResult, ContractError>> + Send + 'a;

    /// Queue one provider-delete background task; `Ok(None)` means no such
    /// provider.
    ///
    /// The body reserves a task-map entry, writes the run journal (through
    /// [`BackgroundTaskJournal`], three calls) and spawns a worker that owns a
    /// cloned host. Only the app can name the host it clones, and the reserved
    /// entry is the process's own `LocalProviderDeleteTaskState`.
    ///
    /// `created_by` is carried verbatim; the admin route passes `"admin"`.
    fn submit_provider_delete_task<'a>(
        &'a self,
        provider_id: &'a str,
        created_by: Option<&'a str>,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a;

    /// Attach the process's admin audit event to a response.
    ///
    /// The event type (`AdminAuditEvent`), its insertion point (response
    /// extensions) and its redaction rules are the app's audit subsystem; the
    /// crate only says which event, action and target to record.
    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body>;
}
