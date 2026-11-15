//! Gateway-facing routing surface: everything here is a re-export.
//!
//! Policy resolution, mutation application, trace seeding and the request-scoped
//! disconnect flag live in `aether-routing-core`. Routing-group selection lives in
//! `aether-gateway-data` because it reads
//! `aether_data_contracts::repository::routing_profiles`, and `aether-data-contracts`
//! already depends on `aether-routing-core`, so pushing selection into
//! `aether-routing-core` would close that edge into a cycle.
//!
//! The re-exports below keep `crate::routing::…` the one import path the handlers
//! use, including `crate::routing::selection::…`.

pub(crate) use aether_gateway_data::routing_selection as selection;
pub(crate) use aether_routing_core::{
    apply_routing_mutation_plan_to_request as apply_routing_mutation_plan,
    build_routing_trace_seed, resolve_gateway_routing_policy,
    resolve_gateway_static_default_routing_policy, GatewayRoutingPolicyInput,
    GatewayStaticRoutingPolicyInput,
};
pub(crate) use selection::{
    select_gateway_routing_group, GatewayRoutingGroupSelection, GatewayRoutingSelectionError,
    GatewayRoutingSelectionInput, ROUTING_GROUP_HEADER,
};
