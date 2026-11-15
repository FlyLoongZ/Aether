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
//! Three things live here that were app-local only because the data code needed
//! them:
//!
//! - [`LocalMutationOutcome`] — the "applied / not found / invalid /
//!   unavailable" shape shared by every local mutation path.
//! - [`DbOperationObserver`] — the sink for per-request database timings. The
//!   crate measures, the gateway decides where the numbers go.
//! - [`GatewayDataConfig`] / [`GatewayDataState`] — the facade itself.

pub mod auth;
pub mod candidate_queue;
pub mod candidate_selection;
pub mod candidates;
pub mod config;
pub mod db_observation;
pub mod decision_trace;
pub mod local_mutation;
pub mod state;

pub use config::GatewayDataConfig;
pub use db_observation::{
    install_db_operation_observer, observe_db_operation, DbOperationObserver,
    NoopDbOperationObserver,
};
pub use local_mutation::LocalMutationOutcome;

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
