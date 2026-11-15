//! Gateway data layer.
//!
//! The implementation lives in `aether_gateway_data`; re-exported here so the
//! rest of the gateway keeps using `crate::data::…` paths unchanged. The module
//! names are re-exported as modules (not flattened) because call sites are
//! written as `crate::data::auth::…`, `crate::data::candidate_selection::…`, and
//! so on.

pub use aether_gateway_data::GatewayDataConfig;
pub(crate) use aether_gateway_data::{
    auth, candidate_selection, candidates, decision_trace, state, GatewayDataState,
};

#[cfg(test)]
mod tests;
