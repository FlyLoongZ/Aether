use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::actions::{RoutingSchedulingMode, RoutingSetPriorityMode};
use crate::ranking::{CandidateKind, RoutingCandidateRankVector};
use crate::{MutationPlan, ResolvedRoutingPolicy};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingPatchSummary {
    #[serde(default)]
    pub body_paths: Vec<String>,
    #[serde(default)]
    pub header_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_action: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingCandidateTrace {
    pub candidate_kind: CandidateKind,
    pub provider_id: String,
    pub endpoint_id: String,
    pub model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    pub ranking_vector: RoutingCandidateRankVector,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_order: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingPoolExpansionTrace {
    pub pool_group_id: String,
    pub key_id: String,
    #[serde(default)]
    pub pool_ranking_vector: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool_skip_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_order: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutingRuntimeFacts {
    #[serde(default)]
    pub cache_affinity_hit: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sticky_key_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_balance_seed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scheduler_mode: Option<RoutingSchedulingMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority_mode: Option<RoutingSetPriorityMode>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RoutingDecisionTrace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_multiplier: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_version: Option<i64>,
    pub selection_source: String,
    #[serde(default)]
    pub selected_rules: Vec<String>,
    pub original_model: String,
    pub resolved_model: String,
    pub client_api_format: String,
    #[serde(default)]
    pub client_request_patch_summary: RoutingPatchSummary,
    #[serde(default)]
    pub provider_request_patch_summary: RoutingPatchSummary,
    #[serde(default)]
    pub global_candidates: Vec<RoutingCandidateTrace>,
    #[serde(default)]
    pub pool_expansion: Vec<RoutingPoolExpansionTrace>,
    #[serde(default)]
    pub runtime_facts: RoutingRuntimeFacts,
}

impl RoutingDecisionTrace {
    pub fn to_extra_data_value(&self) -> Value {
        serde_json::json!({ "routing_trace": self })
    }
}

pub fn build_routing_trace_seed(
    policy: &ResolvedRoutingPolicy,
    client_api_format: &str,
) -> RoutingDecisionTrace {
    RoutingDecisionTrace {
        billing_multiplier: Some(policy.billing_multiplier),
        group_id: policy.group_id.clone(),
        group_name: policy.group_name.clone(),
        group_version: policy.group_version,
        selection_source: policy.selection_source.clone(),
        selected_rules: policy
            .matched_rules
            .iter()
            .map(|rule| rule.id.clone())
            .collect(),
        original_model: policy.requested_model.clone(),
        resolved_model: policy.resolved_model.clone(),
        client_api_format: client_api_format.to_string(),
        client_request_patch_summary: routing_patch_summary(&policy.mutation_plan),
        runtime_facts: RoutingRuntimeFacts {
            scheduler_mode: Some(policy.scheduling_mode),
            priority_mode: Some(policy.priority_mode),
            ..Default::default()
        },
        ..RoutingDecisionTrace::default()
    }
}

fn routing_patch_summary(plan: &MutationPlan) -> RoutingPatchSummary {
    RoutingPatchSummary {
        body_paths: plan
            .body_patch
            .iter()
            .map(|operation| operation.path().to_string())
            .collect(),
        header_names: plan
            .header_patch
            .iter()
            .map(|operation| operation.name().to_string())
            .collect(),
        failed_action: None,
    }
}
