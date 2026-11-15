//! Shim for the management-token permission model.
//!
//! The catalog, the permission keys, the mode/summary narration, and the
//! route-permission decision moved to `aether-gateway-control`: they are pure,
//! and every admin surface speaks them. What stays here is the app-side test
//! module, plus the handful of names it reaches through `use super::*`.

pub(crate) use aether_gateway_control::management_token_permissions::*;

// `management_token_permissions_tests.rs` uses `super::*` to name these; in the
// moved module they are ordinary private imports, so re-export them for the
// test build only.
#[cfg(test)]
pub(crate) use aether_gateway_control::GatewayControlDecision;
#[cfg(test)]
pub(crate) use axum::http;
#[cfg(test)]
pub(crate) use serde_json::Value;
#[cfg(test)]
pub(crate) use std::collections::BTreeSet;

#[cfg(test)]
#[path = "management_token_permissions_tests.rs"]
mod tests;
