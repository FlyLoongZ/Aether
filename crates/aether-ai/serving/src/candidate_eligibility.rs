//! Who is allowed to be a candidate: the eligibility half of planning.
//!
//! These rules are the planner's policy, not its adapter — they read a transport
//! snapshot and a routing policy and answer with a skip reason. They lived in the
//! gateway because the loop that calls them did; the loop moved here first
//! (`candidate_resolution` / `candidate_ranking`), so the rules follow it.
//!
//! Two near-identical rules stayed behind: they parse the admin provider pool
//! config, and `aether-domain-provider` depends on this crate.

use aether_ai_formats::api::{api_format_alias_matches, normalize_api_format_alias};
use aether_ai_formats::planner_pure::normalize_request_auth_channel;
use aether_contracts::unix_time::current_unix_ms;
use aether_provider_transport::{
    provider_types::provider_runtime_policy, CandidateTransportPolicyFacts,
    GatewayProviderTransportSnapshot,
};
use aether_routing_core::ResolvedRoutingPolicy;
use aether_scheduler_core::{
    matches_affinity_target, ClientSessionAffinity, SchedulerAffinityScope,
    SchedulerAffinityTarget, SchedulerMinimalCandidateSelectionCandidate, SchedulerOrderingConfig,
    SchedulerSchedulingMode,
};

use crate::candidate_vocabulary::{EligibleLocalExecutionCandidate, LocalExecutionCandidateKind};
use crate::{AiRankingContextConfig, AiRankingSchedulingMode};

pub fn candidate_transport_policy_facts(
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
) -> CandidateTransportPolicyFacts<'_> {
    CandidateTransportPolicyFacts {
        endpoint_api_format: candidate.endpoint_api_format.as_str(),
        global_model_name: candidate.global_model_name.as_str(),
        selected_provider_model_name: candidate.selected_provider_model_name.as_str(),
        mapping_matched_model: candidate.mapping_matched_model.as_deref(),
    }
}

pub fn pool_group_common_transport_skip_reason(
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
    transport: &GatewayProviderTransportSnapshot,
) -> Option<&'static str> {
    if !transport.provider.is_active {
        return Some("provider_inactive");
    }
    if !transport.endpoint.is_active {
        return Some("endpoint_inactive");
    }
    if !api_format_alias_matches(
        candidate.endpoint_api_format.as_str(),
        transport.endpoint.api_format.trim(),
    ) {
        return Some("endpoint_api_format_changed");
    }
    None
}

pub fn candidate_auth_channel_skip_reason(
    transport: &GatewayProviderTransportSnapshot,
    request_auth_channel: Option<&str>,
) -> Option<&'static str> {
    let request_auth_channel = normalize_request_auth_channel(request_auth_channel?)?;
    let upstream_auth_channel = resolve_transport_request_auth_channel(transport)?;
    if request_auth_channel == upstream_auth_channel {
        return None;
    }
    auth_channel_mismatch_is_explicitly_disabled_for_format(transport)
        .then_some("auth_channel_mismatch")
}

pub fn resolve_transport_request_auth_channel(
    transport: &GatewayProviderTransportSnapshot,
) -> Option<&'static str> {
    let auth_type = resolve_transport_auth_type_for_endpoint_format(transport);
    let provider_policy = provider_runtime_policy(&transport.provider.provider_type);
    match auth_type.as_str() {
        "api_key" => Some("api_key"),
        "bearer" => Some("bearer_like"),
        "oauth" if provider_policy.oauth_is_bearer_like => Some("bearer_like"),
        _ => None,
    }
}

pub fn resolve_transport_auth_type_for_endpoint_format(
    transport: &GatewayProviderTransportSnapshot,
) -> String {
    let default_auth_type = transport.key.auth_type.trim().to_ascii_lowercase();
    let api_format = normalize_api_format_alias(&transport.endpoint.api_format);
    transport
        .key
        .auth_type_by_format
        .as_ref()
        .and_then(serde_json::Value::as_object)
        .and_then(|overrides| {
            overrides
                .get(&api_format)
                .or_else(|| overrides.get(transport.endpoint.api_format.trim()))
        })
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|value| matches!(value.as_str(), "api_key" | "bearer"))
        .unwrap_or(default_auth_type)
}

pub fn auth_channel_mismatch_is_explicitly_disabled_for_format(
    transport: &GatewayProviderTransportSnapshot,
) -> bool {
    let api_format = normalize_api_format_alias(&transport.endpoint.api_format);
    let Some(items) = transport
        .key
        .allow_auth_channel_mismatch_formats
        .as_ref()
        .and_then(serde_json::Value::as_array)
    else {
        return false;
    };
    !items
        .iter()
        .filter_map(serde_json::Value::as_str)
        .any(|item| normalize_api_format_alias(item) == api_format)
}

pub fn ai_ranking_context_config(
    ordering_config: SchedulerOrderingConfig,
) -> AiRankingContextConfig {
    AiRankingContextConfig {
        priority_mode: ordering_config.priority_mode,
        scheduling_mode: ai_ranking_scheduling_mode(ordering_config.scheduling_mode),
        load_balance_seed: current_unix_ms(),
    }
}

pub fn ai_ranking_scheduling_mode(mode: SchedulerSchedulingMode) -> AiRankingSchedulingMode {
    match mode {
        SchedulerSchedulingMode::FixedOrder => AiRankingSchedulingMode::FixedOrder,
        SchedulerSchedulingMode::CacheAffinity => AiRankingSchedulingMode::CacheAffinity,
        SchedulerSchedulingMode::LoadBalance => AiRankingSchedulingMode::LoadBalance,
    }
}

pub fn routing_overlaid_candidate(
    routing_policy: Option<&ResolvedRoutingPolicy>,
    kind: LocalExecutionCandidateKind,
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
) -> SchedulerMinimalCandidateSelectionCandidate {
    let Some(policy) = routing_policy else {
        return candidate.clone();
    };
    let mut overlaid = candidate.clone();
    overlaid.provider_priority = policy
        .ranking_overlay
        .provider_priority(candidate.provider_id.as_str(), candidate.provider_priority);
    let overlaid_key_priority = match kind {
        LocalExecutionCandidateKind::SingleKey => policy
            .ranking_overlay
            .key_priority_override_matching_format(candidate.key_id.as_str(), |format| {
                api_format_alias_matches(format, candidate.endpoint_api_format.as_str())
            })
            .or_else(|| {
                policy
                    .ranking_overlay
                    .key_priority_overrides
                    .get(candidate.key_id.as_str())
                    .copied()
            }),
        LocalExecutionCandidateKind::PoolGroup => policy
            .ranking_overlay
            .pool_priority_overrides
            .get(candidate.provider_id.as_str())
            .copied(),
    };
    if let Some(overlaid_key_priority) = overlaid_key_priority {
        overlaid.key_internal_priority = overlaid_key_priority;
        overlaid.key_global_priority_for_format = Some(overlaid_key_priority);
    }
    overlaid
}

pub fn has_explicit_session_affinity(
    client_session_affinity: Option<&ClientSessionAffinity>,
) -> bool {
    client_session_affinity.is_some_and(ClientSessionAffinity::has_session_key)
}

pub fn scheduler_affinity_scope_for_routing_policy(
    routing_policy: Option<&ResolvedRoutingPolicy>,
) -> Option<SchedulerAffinityScope> {
    let policy = routing_policy?;
    let group_id = policy
        .group_id
        .as_deref()
        .map(str::trim)
        .filter(|group_id| !group_id.is_empty())?;
    Some(SchedulerAffinityScope::new(group_id, policy.group_version))
}

/// One provider's pool configuration is present at all — the pool scheduler only
/// runs for provider groups that declared `config.pool_advanced`.
pub fn provider_transport_uses_pool(transport: &GatewayProviderTransportSnapshot) -> bool {
    aether_provider_pool::config::admin_provider_pool_config_from_config_value(
        transport.provider.config.as_ref(),
    )
    .is_some()
}

pub fn routing_policy_candidate_skip_reason(
    routing_policy: Option<&ResolvedRoutingPolicy>,
    candidate: &SchedulerMinimalCandidateSelectionCandidate,
    transport: &GatewayProviderTransportSnapshot,
) -> Option<&'static str> {
    let policy = routing_policy?;
    if !policy
        .ranking_overlay
        .provider_allowed(candidate.provider_id.as_str())
    {
        return Some("routing_profile_disallowed_provider");
    }
    if !provider_transport_uses_pool(transport)
        && !policy
            .ranking_overlay
            .key_allowed(candidate.key_id.as_str())
    {
        return Some("routing_profile_disallowed_key");
    }
    None
}

/// Pool groups stick to the provider/endpoint pair; single keys compare against
/// the whole affinity target. The pool branch is why this rule needs the parser.
pub fn cached_affinity_matches_local_execution_scope(
    eligible: &EligibleLocalExecutionCandidate,
    target: &SchedulerAffinityTarget,
) -> bool {
    if provider_transport_uses_pool(eligible.transport.as_ref()) {
        return eligible.candidate.provider_id == target.provider_id
            && eligible.candidate.endpoint_id == target.endpoint_id;
    }

    matches_affinity_target(&eligible.candidate, target)
}
