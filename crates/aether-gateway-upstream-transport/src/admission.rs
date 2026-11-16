//! Shared upstream execution gate port.
//!
//! The stream candidate loop and long-lived WebSocket turns both need to
//! participate in the same gateway-wide upstream execution gate.  The gate
//! itself and the queue budget live in the gateway app (`AppState`), so this
//! crate only defines the provider port; the gateway app implements it for
//! `AppState` and owns the `GatewayError`-shaped acquisition helper.

use std::time::Duration;

use aether_runtime::ConcurrencyGate;

/// Stage/gate name used for `AdmissionTimeout` reporting and diagnostics.
pub const UPSTREAM_EXECUTION_GATE_NAME: &str = "gateway_upstream_execution";

/// Supplies the gateway-wide upstream execution gate and its queue budget.
pub trait UpstreamExecutionGateProvider {
    fn upstream_execution_gate(&self) -> Option<&ConcurrencyGate>;
    fn upstream_execution_gate_queue_budget(&self) -> Duration;
}
