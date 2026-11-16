//! Gateway data layer.
//!
//! Owns `GatewayDataState` — the repository wiring every gateway surface talks
//! to — plus the caches layered on top of it, and the row-selection helpers the
//! scheduler and candidate planner read through.
//!
//! This crate exists so handler crates (public, proxy, admin) can depend on the
//! data layer without depending on the gateway binary. The dependency arrow must
//! never point the other way: `apps/aether-gateway` depends on this crate.
//!
//! Seven things live here that were app-local only because the data code needed
//! them:
//!
//! - [`LocalMutationOutcome`] — the "applied / not found / invalid /
//!   unavailable" shape shared by every local mutation path.
//! - [`DbOperationObserver`] — the sink for per-request database timings. The
//!   crate measures, the gateway decides where the numbers go.
//! - [`GatewayDataConfig`] / [`GatewayDataState`] — the facade itself.
//! - [`request_candidate_runtime`] — the request-candidate write path: seeding a
//!   candidate slot, moving it through `available`/`skipped`/`streaming`/
//!   terminal, and the log lines that go with each write. It is generic over the
//!   reader/writer traits its host implements, so nothing here names the
//!   gateway's `AppState`.
//! - [`routing_selection`] — turning a routing-group header, an API key's saved
//!   group and the binding table into the group that serves one request.
//! - [`health_options`] — the three option values the health-monitor payload
//!   builders take (two "which columns" structs and the `?dimension=` enum).
//!   They are shared by the public catalogue in the binary and by
//!   `aether-admin-endpoint`, so they cannot live in either.
//! - [`health_timeline`] — the 60-segment health timeline every health surface
//!   draws, as pure functions over the rows. Once a copy in one handler crate,
//!   now one implementation both callers read.

pub mod admin_views;
pub use admin_views::GatewayAdminPaymentCallbackView;
pub mod auth;
pub mod candidate_queue;
pub mod candidate_selection;
pub mod candidates;
pub mod config;
pub mod db_observation;
pub mod decision_trace;
pub mod health_options;
pub mod health_timeline;
pub mod local_mutation;
pub mod request_candidate_runtime;
pub mod routing_selection;
pub mod state;

pub use config::GatewayDataConfig;
pub use db_observation::{
    install_db_operation_observer, observe_db_operation, DbOperationObserver,
    NoopDbOperationObserver,
};
pub use health_options::{
    ApiFormatHealthMonitorOptions, HealthMonitorRelationDimension, ModelHealthMonitorOptions,
};
pub use local_mutation::LocalMutationOutcome;
pub use request_candidate_runtime::{
    ensure_execution_request_candidate_slot, persist_available_local_candidate,
    persist_local_request_candidate_status_record, persist_skipped_local_candidate,
    record_local_request_candidate_extra_data, record_local_request_candidate_status,
    record_local_request_candidate_status_snapshot, record_report_request_candidate_status,
    resolve_locally_actionable_request_candidate_report_context,
    resolve_request_candidate_required_capabilities, snapshot_local_request_candidate_status,
    try_enqueue_local_request_candidate_status_snapshot, LocalCandidatePersistenceInput,
    LocalRequestCandidateStatusSnapshot, RequestCandidateRuntimeCapabilityReader,
    RequestCandidateRuntimeReader, RequestCandidateRuntimeWriter,
};
pub use routing_selection::{
    routing_group_is_user_visible, select_gateway_routing_group, GatewayRoutingGroupSelection,
    GatewayRoutingSelectionError, GatewayRoutingSelectionInput, ROUTING_GROUP_HEADER,
};

use aether_contracts::ContractError;
pub use state::GatewayDataState;

/// Reads the front-door rate limiter needs from the host.
///
/// Defined here rather than in the gateway so the limiter can take
/// `&(impl RateLimitRuntimeSource + ?Sized)` instead of `&AppState` — that is the
/// shape required for the proxy tree to leave the binary.
pub trait RateLimitRuntimeSource {
    /// Runtime key/value state used for the distributed rate-limit counter.
    fn rate_limit_runtime_state(&self) -> &aether_runtime_state::RuntimeState;

    /// Reads one system-config value, using the same cache windows as the rest of
    /// the gateway.
    fn read_system_config_json_value(
        &self,
        key: &str,
    ) -> impl std::future::Future<Output = Result<Option<serde_json::Value>, ContractError>>;
}
