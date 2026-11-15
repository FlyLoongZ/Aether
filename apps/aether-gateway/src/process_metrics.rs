//! Thin re-export of the process resource monitor.
//!
//! Sampling process/host resources is service-agnostic, so the implementation
//! lives in `aether_runtime::process_metrics`. This module keeps the existing
//! `crate::process_metrics::…` paths working unchanged.

pub(crate) use aether_runtime::GatewayProcessResourceMonitor;
