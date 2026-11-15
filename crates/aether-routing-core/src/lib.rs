mod actions;
mod apply;
pub mod client_routing;
mod conditions;
mod failover;
mod model;
mod mutations;
mod policy;
mod ranking;
mod resolve;
mod trace;
mod validation;

pub use actions::{
    RoutingAction, RoutingHeaderPatch, RoutingJsonPatchOperation, RoutingRulePhase,
    RoutingSchedulingMode, RoutingSetPriorityMode,
};
pub use apply::apply_routing_mutation_plan;
pub use client_routing::{
    apply_routing_mutation_plan_to_request, cancel_on_client_disconnect,
    configure_client_disconnect, resolve_gateway_routing_policy,
    resolve_gateway_static_default_routing_policy, GatewayRoutingPolicyInput,
    GatewayStaticRoutingPolicyInput, CANCEL_ON_CLIENT_DISCONNECT,
};
pub use conditions::{RoutingCondition, RoutingConditionContext, RoutingConditionOp};
pub use failover::{
    validate_routing_failover_rules, RoutingFailoverRule, RoutingFailoverRules,
    MAX_ROUTING_FAILOVER_PATTERN_BYTES, MAX_ROUTING_FAILOVER_RULES,
};
pub use model::{
    RoutingDefaultPolicy, RoutingExecutionPolicy, RoutingGroupBinding, RoutingGroupBindingSubject,
    RoutingGroupConfig, RoutingGroupRecord, RoutingGroupVersionRecord, RoutingModelPolicy,
    RoutingPoolPolicyOverride, RoutingRule, RoutingSchedulingPreset, DEFAULT_STICKY_KEY_ATTEMPTS,
};
pub use mutations::{
    apply_json_patch_operations, validate_header_patch, validate_json_patch_operations,
    HeaderMutation, MutationError, MutationPlan,
};
pub use policy::{
    resolve_routing_policy, MatchedRoutingRule, ResolvedRoutingPolicy, RoutingPolicyError,
    RoutingPolicyInput,
};
pub use ranking::{
    rank_vector_for_candidate, CandidateKind, RankingOverlay, RoutingCandidateFacts,
    RoutingCandidateRankVector, ROUTING_PRIORITY_UNSPECIFIED,
};
pub use resolve::{
    resolve_routing_group_policy, resolve_static_default_routing_policy, RoutingGroupPolicyInput,
    RoutingResolutionError, StaticRoutingPolicyInput,
};
pub use trace::build_routing_trace_seed;
pub use trace::{
    RoutingCandidateTrace, RoutingDecisionTrace, RoutingPatchSummary, RoutingPoolExpansionTrace,
    RoutingRuntimeFacts,
};
pub use validation::{
    validate_routing_group_config, RoutingValidationError, MAX_ROUTING_ALLOWED_KEYS,
};
