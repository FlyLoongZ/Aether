//! Gateway-level routing policy resolution.
//!
//! HTTP-neutral layer between a stored routing-group config and a
//! [`ResolvedRoutingPolicy`]: decides whether the full resolver is needed,
//! parses the static default policy, and maps every failure onto
//! [`RoutingResolutionError`].
//!
//! Side effects stay with the caller. This module itself never mutates request
//! state: [`crate::client_routing::resolve_gateway_routing_policy`] is the
//! wrapper that publishes the resolved `execution_policy` to the request-scoped
//! disconnect flag after this function returns.

use serde_json::Value;
use std::collections::BTreeMap;

use crate::{
    resolve_routing_policy, validate_routing_failover_rules, MutationPlan, RankingOverlay,
    ResolvedRoutingPolicy, RoutingDefaultPolicy, RoutingExecutionPolicy, RoutingGroupConfig,
    RoutingPolicyError, RoutingPolicyInput, RoutingRulePhase, RoutingSchedulingMode,
    RoutingSetPriorityMode, DEFAULT_STICKY_KEY_ATTEMPTS,
};

/// Failure modes of gateway-level routing policy resolution.
///
/// Deliberately HTTP-neutral: the variants carry no status code. The messages
/// mirror what the gateway sends to clients; [`crate::client_routing`] maps a
/// variant onto the cross-crate `ContractError`, and every variant there becomes
/// `400 Bad Request`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RoutingResolutionError {
    #[error("invalid routing group config")]
    InvalidGroupConfig,
    #[error("invalid routing mutation")]
    InvalidMutation,
    #[error("requested model is not allowed by routing policy")]
    ModelNotAllowed,
}

#[derive(Debug, Clone)]
pub struct RoutingGroupPolicyInput<'a> {
    pub group_id: Option<&'a str>,
    pub group_version: Option<i64>,
    pub group_config_json: &'a Value,
    pub selection_source: &'a str,
    pub requested_model: &'a str,
    pub resolved_model: &'a str,
    pub api_format: &'a str,
    pub user_id: Option<&'a str>,
    pub api_key_id: Option<&'a str>,
    pub headers: &'a Value,
    pub body: &'a Value,
    pub phase: RoutingRulePhase,
}

#[derive(Debug, Clone)]
pub struct StaticRoutingPolicyInput<'a> {
    pub group_id: Option<&'a str>,
    pub group_version: Option<i64>,
    pub group_config_json: &'a Value,
    pub selection_source: &'a str,
    pub requested_model: &'a str,
    pub resolved_model: &'a str,
}

pub fn resolve_routing_group_policy(
    input: RoutingGroupPolicyInput<'_>,
) -> Result<ResolvedRoutingPolicy, RoutingResolutionError> {
    if let Some(policy) = resolve_static_default_routing_policy(StaticRoutingPolicyInput {
        group_id: input.group_id,
        group_version: input.group_version,
        group_config_json: input.group_config_json,
        selection_source: input.selection_source,
        requested_model: input.requested_model,
        resolved_model: input.resolved_model,
    })? {
        return Ok(policy);
    }

    let config = serde_json::from_value::<RoutingGroupConfig>(input.group_config_json.clone())
        .map_err(|_| invalid_routing_group_config())?;
    let policy = resolve_routing_policy(
        &config,
        RoutingPolicyInput {
            group_id: input.group_id,
            group_version: input.group_version,
            selection_source: input.selection_source,
            requested_model: input.requested_model,
            resolved_model: input.resolved_model,
            api_format: input.api_format,
            user_id: input.user_id,
            api_key_id: input.api_key_id,
            headers: input.headers,
            body: input.body,
            phase: input.phase,
        },
    )
    .map_err(routing_policy_error)?;
    Ok(policy)
}

pub fn resolve_static_default_routing_policy(
    input: StaticRoutingPolicyInput<'_>,
) -> Result<Option<ResolvedRoutingPolicy>, RoutingResolutionError> {
    let Some(default_policy) = static_default_policy_fields(input.group_config_json)? else {
        return Ok(None);
    };
    let billing_multiplier = match input.group_config_json.get("billing_multiplier") {
        Some(value) => value
            .as_f64()
            .filter(|value| value.is_finite() && *value >= 0.0)
            .ok_or_else(invalid_routing_group_config)?,
        None => 1.0,
    };

    Ok(Some(ResolvedRoutingPolicy {
        billing_multiplier,
        group_id: input.group_id.map(str::to_string),
        group_name: None,
        group_version: input.group_version,
        selection_source: input.selection_source.to_string(),
        requested_model: input.requested_model.to_string(),
        resolved_model: input.resolved_model.to_string(),
        priority_mode: RoutingSetPriorityMode::Provider,
        scheduling_mode: default_policy.scheduling_mode,
        keep_priority_on_conversion: default_policy.keep_priority_on_conversion,
        sticky_key_attempts: default_policy.sticky_key_attempts,
        execution_policy: default_policy.execution_policy,
        ranking_overlay: RankingOverlay::default(),
        mutation_plan: MutationPlan::default(),
        pool_policy_overrides: BTreeMap::new(),
        matched_rules: Vec::new(),
    }))
}

fn static_default_policy_fields(
    config_json: &Value,
) -> Result<Option<RoutingDefaultPolicy>, RoutingResolutionError> {
    let Some(object) = config_json.as_object() else {
        return Ok(None);
    };
    // A strategy's default policy applies to every model. Provider exclusions,
    // model policies and rules require the full resolver to build the overlay;
    // unknown legacy fields (including the removed group allowlist) are ignored.
    if !routing_array_field_is_missing_or_empty(object, "disabled_providers")
        || !routing_array_field_is_missing_or_empty(object, "model_policies")
        || !routing_array_field_is_missing_or_empty(object, "rules")
    {
        return Ok(None);
    }

    let Some(default_policy) = object.get("default_policy") else {
        return Ok(Some(RoutingDefaultPolicy::default()));
    };
    let Some(default_policy) = default_policy.as_object() else {
        return Ok(None);
    };

    let priority_mode = routing_enum_field(
        default_policy.get("priority_mode"),
        RoutingSetPriorityMode::default,
    )?;
    let scheduling_mode = routing_enum_field(
        default_policy.get("scheduling_mode"),
        RoutingSchedulingMode::default,
    )?;
    let keep_priority_on_conversion = match default_policy.get("keep_priority_on_conversion") {
        Some(value) => value.as_bool().ok_or_else(invalid_routing_group_config)?,
        None => false,
    };
    let sticky_key_attempts = match default_policy.get("sticky_key_attempts") {
        Some(value) => value
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(invalid_routing_group_config)?,
        None => DEFAULT_STICKY_KEY_ATTEMPTS,
    };
    let execution_policy: RoutingExecutionPolicy =
        serde_json::from_value(Value::Object(default_policy.clone()))
            .map_err(|_| invalid_routing_group_config())?;
    validate_routing_failover_rules(&execution_policy.failover_rules)
        .map_err(|_| invalid_routing_group_config())?;

    Ok(Some(RoutingDefaultPolicy {
        priority_mode,
        scheduling_mode,
        keep_priority_on_conversion,
        sticky_key_attempts,
        execution_policy,
    }))
}

fn routing_array_field_is_missing_or_empty(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> bool {
    match object.get(key) {
        None => true,
        Some(Value::Array(values)) => values.is_empty(),
        Some(_) => false,
    }
}

fn routing_enum_field<T>(
    value: Option<&Value>,
    default: impl FnOnce() -> T,
) -> Result<T, RoutingResolutionError>
where
    T: serde::de::DeserializeOwned,
{
    match value {
        Some(value) => {
            serde_json::from_value(value.clone()).map_err(|_| invalid_routing_group_config())
        }
        None => Ok(default()),
    }
}

fn routing_policy_error(error: RoutingPolicyError) -> RoutingResolutionError {
    match error {
        RoutingPolicyError::InvalidConfig(_) => RoutingResolutionError::InvalidGroupConfig,
        RoutingPolicyError::InvalidMutation(_) => RoutingResolutionError::InvalidMutation,
        RoutingPolicyError::ModelNotAllowed(_) => RoutingResolutionError::ModelNotAllowed,
    }
}

fn invalid_routing_group_config() -> RoutingResolutionError {
    RoutingResolutionError::InvalidGroupConfig
}
