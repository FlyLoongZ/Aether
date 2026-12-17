//! Thin re-export of node-local execution activity tracking.
//!
//! The activity history is provider/model telemetry with no data-layer or
//! gateway dependencies, so it lives in `aether-provider-runtime` alongside the
//! demand guards that own it. This module keeps `crate::execution_activity::…`
//! paths working unchanged (including `AppState::execution_activity`).

pub(crate) use aether_provider_runtime::ExecutionActivity;
