//! Gateway data layer.
//!
//! Owns `GatewayDataState`, the repository wiring every gateway surface talks
//! to, plus the caches layered on it and the row-selection helpers the
//! scheduler and candidate planner read through. Handler crates (public, proxy,
//! admin) depend on this crate instead of on the gateway binary, and the
//! dependency arrow never points the other way.
//!
//! It also holds pieces the data code needed that no single app could own:
//! [`LocalMutationOutcome`], [`DbOperationObserver`], [`routing_selection`],
//! [`health_options`] (shared with `aether-domain-endpoint`), [`health_timeline`]
//! and [`request_candidate_runtime`], generic over its host's ports.
//! [`gemini_file_mapping`] is the same shape without a port: the request path's
//! report effects and the admin upload both write the mapping through it.

pub mod admin_views;
pub use admin_views::GatewayAdminPaymentCallbackView;
pub mod auth;
pub mod candidate_queue;
pub mod candidate_selection;
pub mod candidates;
pub mod config;
pub mod db_observation;
pub mod decision_trace;
pub mod gemini_file_mapping;
pub mod health_options;
pub mod health_timeline;
pub mod local_mutation;
pub mod request_candidate_runtime;
pub mod routing_selection;
pub mod state;

pub use config::GatewayDataConfig;
pub use db_observation::{
    install_db_operation_observer, observe_db_operation, DbOperationObserver,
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

pub use state::GatewayDataState;

/// Reads the front-door rate limiter needs from the host.
///
/// Defined here so the limiter takes `&(impl RateLimitRuntimeSource + ?Sized)`
/// instead of `&AppState`, as the proxy tree needs to leave the binary.
pub trait RateLimitRuntimeSource: aether_contracts::SystemConfigJsonReader {
    /// Runtime key/value state used for the distributed rate-limit counter.
    fn rate_limit_runtime_state(&self) -> &aether_runtime_state::RuntimeState;
}
