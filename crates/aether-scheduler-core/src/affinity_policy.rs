//! Scheduler affinity policy carried through request report context.
//!
//! The policy context is derived from a resolved routing policy and stashed in
//! the routing report context so later stages can tell whether cache affinity is
//! enabled without re-resolving. Pure: no storage, no HTTP.

use std::time::Duration;

use crate::SchedulerAffinityScope;
use aether_routing_core::{ResolvedRoutingPolicy, RoutingSchedulingMode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SCHEDULER_AFFINITY_TTL: Duration = Duration::from_secs(300);
pub const SCHEDULER_AFFINITY_POLICY_REPORT_FIELD: &str = "scheduler_affinity_policy";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchedulerAffinityPolicyContext {
    pub scheduling_mode: RoutingSchedulingMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<SchedulerAffinityScope>,
}

impl SchedulerAffinityPolicyContext {
    pub fn from_routing_policy(policy: &ResolvedRoutingPolicy) -> Self {
        let scope = policy
            .group_id
            .as_deref()
            .map(str::trim)
            .filter(|group_id| !group_id.is_empty())
            .map(|group_id| SchedulerAffinityScope::new(group_id, policy.group_version));
        Self {
            scheduling_mode: policy.scheduling_mode,
            scope,
        }
    }

    pub fn cache_affinity_enabled(&self) -> bool {
        self.scheduling_mode == RoutingSchedulingMode::CacheAffinity
    }
}

pub fn scheduler_affinity_policy_context_from_report_context(
    report_context: Option<&Value>,
) -> Option<SchedulerAffinityPolicyContext> {
    report_context
        .and_then(|context| context.get(SCHEDULER_AFFINITY_POLICY_REPORT_FIELD))
        .and_then(|value| serde_json::from_value(value.clone()).ok())
}

pub fn insert_scheduler_affinity_policy_report_context_field(
    extra_fields: &mut serde_json::Map<String, Value>,
    routing_policy: Option<&ResolvedRoutingPolicy>,
) {
    let Some(routing_policy) = routing_policy else {
        return;
    };
    let context = SchedulerAffinityPolicyContext::from_routing_policy(routing_policy);
    if let Ok(value) = serde_json::to_value(context) {
        extra_fields.insert(SCHEDULER_AFFINITY_POLICY_REPORT_FIELD.to_string(), value);
    }
}
