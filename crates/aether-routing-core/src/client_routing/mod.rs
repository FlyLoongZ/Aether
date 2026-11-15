//! The routing surface a single client request actually calls.
//!
//! Everything else in this crate is HTTP- and request-neutral: it resolves a stored routing
//! config into a [`crate::ResolvedRoutingPolicy`], applies a mutation plan, builds a trace
//! seed, and reports failures as [`crate::RoutingResolutionError`]. This module adds the two
//! things that only make sense per request:
//!
//! - failures are narrowed to [`ContractError`], so a handler outside this crate needs one
//!   error type instead of one per layer;
//! - a resolved [`crate::RoutingExecutionPolicy`] is published to the request-scoped
//!   disconnect flag (the private `disconnect` module), so the execution layer can ask
//!   whether a request keeps running after the client left without the policy being threaded
//!   through every call.
//!
//! The side effect lives here rather than in the private `resolve` module so that module stays
//! a pure function of its input.

mod disconnect;
mod mutations;
mod resolver;

use aether_contracts::ContractError;

use crate::RoutingResolutionError;

pub use disconnect::{
    cancel_on_client_disconnect, configure_client_disconnect, CANCEL_ON_CLIENT_DISCONNECT,
};
pub use mutations::apply_routing_mutation_plan_to_request;
pub use resolver::{
    resolve_gateway_routing_policy, resolve_gateway_static_default_routing_policy,
    GatewayRoutingPolicyInput, GatewayStaticRoutingPolicyInput,
};

/// A routing-configuration failure is a `400` carrying the variant's own fixed
/// message.
///
/// No message includes config values or the requested model, so a caller may
/// forward it to the client verbatim. Classifying here rather than on
/// [`RoutingResolutionError`] keeps that type free of any HTTP notion.
impl From<RoutingResolutionError> for ContractError {
    fn from(error: RoutingResolutionError) -> Self {
        Self::bad_request(error.to_string())
    }
}
