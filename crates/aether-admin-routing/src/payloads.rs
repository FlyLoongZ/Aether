//! Wire shaping: stored rows to JSON, and a mutation plan to its summary.
//!
//! Pure functions on `aether-data-contracts` / `aether-routing-core` values.
//! The field order and the field set are what the admin console already
//! receives; none of it changed when the family moved.

use std::collections::BTreeMap;

use aether_data_contracts::repository::routing_profiles::{
    StoredRoutingGroup, StoredRoutingGroupBinding, StoredRoutingGroupVersion,
};
use aether_routing_core::{MutationPlan, RoutingHeaderPatch, RoutingPatchSummary};
use axum::http::HeaderMap;
use serde_json::{json, Value};

pub(crate) fn routing_group_payload(group: &StoredRoutingGroup) -> Value {
    json!({
        "id": group.id,
        "name": group.name,
        "description": group.description,
        "enabled": group.enabled,
        "is_system_default": group.is_system_default,
        "sort_order": group.sort_order,
        "config_json": group.config_json,
        "version": group.version,
        "created_at": group.created_at,
        "updated_at": group.updated_at,
    })
}

pub(crate) fn routing_group_binding_payload(binding: &StoredRoutingGroupBinding) -> Value {
    json!({
        "id": binding.id,
        "group_id": binding.group_id,
        "subject_type": binding.subject_type,
        "subject_id": binding.subject_id,
        "is_default": binding.is_default,
        "allow_explicit_select": binding.allow_explicit_select,
        "created_at": binding.created_at,
        "updated_at": binding.updated_at,
    })
}

pub(crate) fn routing_group_version_payload(version: &StoredRoutingGroupVersion) -> Value {
    json!({
        "id": version.id,
        "group_id": version.group_id,
        "version": version.version,
        "config_json": version.config_json,
        "created_at": version.created_at,
        "created_by": version.created_by,
    })
}

pub(crate) fn header_map_payload(headers: &HeaderMap) -> BTreeMap<String, String> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.as_str().to_string(), value.to_string()))
        })
        .collect()
}

pub(crate) fn patch_summary(plan: &MutationPlan) -> RoutingPatchSummary {
    RoutingPatchSummary {
        body_paths: plan
            .body_patch
            .iter()
            .map(|operation| operation.path().to_string())
            .collect(),
        header_names: plan
            .header_patch
            .iter()
            .map(|operation| match operation {
                RoutingHeaderPatch::Set { name, .. } | RoutingHeaderPatch::Remove { name } => {
                    name.clone()
                }
            })
            .collect(),
        failed_action: None,
    }
}
