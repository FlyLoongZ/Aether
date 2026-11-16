//! Route dispatch for the routing-profile family.
//!
//! Two roots — `/api/admin/routing/groups` and `/api/admin/routing/bindings` —
//! and the two sub-routes that are not plain CRUD (`publish`, `dry-run`).
//!
//! What this file does *not* do is decide whether the data layer exists: the
//! caller checked the reader before dispatching, and every write re-checks the
//! writer. `Ok(None)` always means "not this route", never "failed"; the `503`
//! builders are explicit so a missing backend cannot be mistaken for a miss.

use aether_admin_api::{AdminAppState, AdminRequestContext, AdminRouteResult};
use aether_admin_observability::host::data_layer_error;
use aether_contracts::ContractError;
use aether_data_contracts::repository::routing_profiles::{
    CreateRoutingGroupBindingRecord, CreateRoutingGroupRecord, CreateRoutingGroupVersionRecord,
    RoutingGroupLookupKey, UpdateRoutingGroupRecord,
};
use aether_gateway_handler_support::admin_audit::attach_admin_audit_response;
use aether_routing_core::{
    apply_routing_mutation_plan_to_request, build_routing_trace_seed,
    resolve_gateway_routing_policy, GatewayRoutingPolicyInput, RoutingRulePhase,
};
use axum::body::Bytes;
use axum::http;
use axum::response::IntoResponse;
use axum::Json;
use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use crate::host::RoutingHost;
use crate::payloads::{
    header_map_payload, patch_summary, routing_group_binding_payload, routing_group_payload,
    routing_group_version_payload,
};
use crate::requests::{
    build_routing_binding_update_patch, build_routing_group_update_patch, header_map_from_value,
    parse_json_body, routing_binding_query_from_request, validate_config_json,
    AdminRoutingDryRunRequest, AdminRoutingGroupBindingCreateRequest,
    AdminRoutingGroupCreateRequest,
};
use crate::shared::{bad_request_response, data_unavailable_response, not_found_response};

pub(crate) const ROUTING_GROUPS_ROOT: &str = "/api/admin/routing/groups";
pub(crate) const ROUTING_BINDINGS_ROOT: &str = "/api/admin/routing/bindings";

pub(crate) async fn maybe_build_local_admin_routing_response<H: RoutingHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> AdminRouteResult<ContractError> {
    if request_context.route_family() != Some("routing_profiles_manage") {
        return Ok(None);
    }
    if !request_context.path().starts_with("/api/admin/routing/") {
        return Ok(None);
    }
    if !state.data().has_routing_group_reader() {
        return Ok(Some(data_unavailable_response()));
    }

    let response = if request_context.path().starts_with(ROUTING_GROUPS_ROOT) {
        maybe_build_routing_groups_response(state, request_context, request_body).await?
    } else if request_context.path().starts_with(ROUTING_BINDINGS_ROOT) {
        maybe_build_routing_bindings_response(state, request_context, request_body).await?
    } else {
        None
    };
    Ok(response)
}

async fn maybe_build_routing_groups_response<H: RoutingHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> AdminRouteResult<ContractError> {
    let path = normalized_admin_path(request_context.path());
    match (request_context.method(), path.as_str()) {
        (&http::Method::GET, ROUTING_GROUPS_ROOT) => {
            let groups = state
                .data()
                .list_routing_groups()
                .await
                .map_err(data_layer_error)?;
            Ok(Some(
                Json(json!({
                    "items": groups.iter().map(routing_group_payload).collect::<Vec<_>>(),
                    "total": groups.len(),
                }))
                .into_response(),
            ))
        }
        (&http::Method::POST, ROUTING_GROUPS_ROOT) => {
            if !state.data().has_routing_group_writer() {
                return Ok(Some(data_unavailable_response()));
            }
            let payload = parse_json_body::<AdminRoutingGroupCreateRequest>(request_body)?;
            let config_json = payload.config_json.unwrap_or_else(|| json!({}));
            validate_config_json(&config_json)?;
            let now = Utc::now();
            let record = CreateRoutingGroupRecord {
                id: payload.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                name: payload.name,
                description: payload.description,
                enabled: payload.enabled,
                is_system_default: payload.is_system_default,
                sort_order: payload.sort_order,
                config_json,
                version: 1,
                created_at: now,
                updated_at: now,
            };
            let Some(created) = state
                .data()
                .create_routing_group(record)
                .await
                .map_err(data_layer_error)?
            else {
                return Ok(Some(data_unavailable_response()));
            };
            state.invalidate_provider_routing_caches();
            Ok(Some(attach_admin_audit_response(
                Json(routing_group_payload(&created)).into_response(),
                "admin_routing_group_created",
                "create_routing_group",
                "routing_group",
                &created.id,
            )))
        }
        _ => {
            let Some((group_id, suffix)) = routing_group_path_parts(path.as_str()) else {
                return Ok(None);
            };
            match (request_context.method(), suffix.as_deref()) {
                (&http::Method::GET, None) => {
                    let Some(group) = state
                        .data()
                        .find_routing_group(RoutingGroupLookupKey::Id(&group_id))
                        .await
                        .map_err(data_layer_error)?
                    else {
                        return Ok(Some(not_found_response(format!(
                            "routing group {group_id} not found"
                        ))));
                    };
                    Ok(Some(Json(routing_group_payload(&group)).into_response()))
                }
                (&http::Method::PATCH, None) => {
                    if !state.data().has_routing_group_writer() {
                        return Ok(Some(data_unavailable_response()));
                    }
                    let patch = build_routing_group_update_patch(request_body)?;
                    // The trait method keeps the app's `409` classification for a
                    // version conflict and the routing-cache invalidation.
                    let Some(updated) = state.update_routing_group(&group_id, patch).await? else {
                        return Ok(Some(not_found_response(format!(
                            "routing group {group_id} not found"
                        ))));
                    };
                    Ok(Some(attach_admin_audit_response(
                        Json(routing_group_payload(&updated)).into_response(),
                        "admin_routing_group_updated",
                        "update_routing_group",
                        "routing_group",
                        &updated.id,
                    )))
                }
                (&http::Method::DELETE, None) => {
                    if !state.data().has_routing_group_writer() {
                        return Ok(Some(data_unavailable_response()));
                    }
                    if !state
                        .data()
                        .delete_routing_group(&group_id)
                        .await
                        .map_err(data_layer_error)?
                    {
                        return Ok(Some(not_found_response(format!(
                            "routing group {group_id} not found"
                        ))));
                    }
                    state.invalidate_provider_routing_caches();
                    Ok(Some(attach_admin_audit_response(
                        http::StatusCode::NO_CONTENT.into_response(),
                        "admin_routing_group_deleted",
                        "delete_routing_group",
                        "routing_group",
                        &group_id,
                    )))
                }
                (&http::Method::POST, Some("publish")) => {
                    publish_routing_group(state, &group_id).await
                }
                (&http::Method::GET, Some("versions")) => {
                    let versions = state
                        .data()
                        .list_routing_group_versions(&group_id)
                        .await
                        .map_err(data_layer_error)?;
                    Ok(Some(
                        Json(json!({
                            "items": versions.iter().map(routing_group_version_payload).collect::<Vec<_>>(),
                            "total": versions.len(),
                        }))
                        .into_response(),
                    ))
                }
                (&http::Method::POST, Some("dry-run")) => {
                    dry_run_routing_group(state, &group_id, request_body).await
                }
                _ => Ok(None),
            }
        }
    }
}

async fn maybe_build_routing_bindings_response<H: RoutingHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> AdminRouteResult<ContractError> {
    let path = normalized_admin_path(request_context.path());
    match (request_context.method(), path.as_str()) {
        (&http::Method::GET, ROUTING_BINDINGS_ROOT) => {
            let query = routing_binding_query_from_request(request_context)?;
            let bindings = state
                .data()
                .list_routing_group_bindings(&query)
                .await
                .map_err(data_layer_error)?;
            Ok(Some(
                Json(json!({
                    "items": bindings.iter().map(routing_group_binding_payload).collect::<Vec<_>>(),
                    "total": bindings.len(),
                }))
                .into_response(),
            ))
        }
        (&http::Method::POST, ROUTING_BINDINGS_ROOT) => {
            if !state.data().has_routing_group_writer() {
                return Ok(Some(data_unavailable_response()));
            }
            let payload = parse_json_body::<AdminRoutingGroupBindingCreateRequest>(request_body)?;
            let now = Utc::now();
            let record = CreateRoutingGroupBindingRecord {
                id: payload.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                group_id: payload.group_id,
                subject_type: payload.subject_type,
                subject_id: payload.subject_id,
                is_default: payload.is_default,
                allow_explicit_select: payload.allow_explicit_select,
                created_at: now,
                updated_at: now,
            };
            let Some(created) = state
                .data()
                .create_routing_group_binding(record)
                .await
                .map_err(data_layer_error)?
            else {
                return Ok(Some(data_unavailable_response()));
            };
            state.invalidate_provider_routing_caches();
            Ok(Some(attach_admin_audit_response(
                Json(routing_group_binding_payload(&created)).into_response(),
                "admin_routing_group_binding_created",
                "create_routing_group_binding",
                "routing_group_binding",
                &created.id,
            )))
        }
        _ => {
            let Some(binding_id) = routing_binding_id_from_path(path.as_str()) else {
                return Ok(None);
            };
            match *request_context.method() {
                http::Method::PATCH => {
                    if !state.data().has_routing_group_writer() {
                        return Ok(Some(data_unavailable_response()));
                    }
                    let patch = build_routing_binding_update_patch(request_body)?;
                    let Some(updated) = state
                        .data()
                        .update_routing_group_binding(&binding_id, patch)
                        .await
                        .map_err(data_layer_error)?
                    else {
                        return Ok(Some(not_found_response(format!(
                            "routing group binding {binding_id} not found"
                        ))));
                    };
                    state.invalidate_provider_routing_caches();
                    Ok(Some(attach_admin_audit_response(
                        Json(routing_group_binding_payload(&updated)).into_response(),
                        "admin_routing_group_binding_updated",
                        "update_routing_group_binding",
                        "routing_group_binding",
                        &updated.id,
                    )))
                }
                http::Method::DELETE => {
                    if !state.data().has_routing_group_writer() {
                        return Ok(Some(data_unavailable_response()));
                    }
                    if !state
                        .data()
                        .delete_routing_group_binding(&binding_id)
                        .await
                        .map_err(data_layer_error)?
                    {
                        return Ok(Some(not_found_response(format!(
                            "routing group binding {binding_id} not found"
                        ))));
                    }
                    state.invalidate_provider_routing_caches();
                    Ok(Some(attach_admin_audit_response(
                        http::StatusCode::NO_CONTENT.into_response(),
                        "admin_routing_group_binding_deleted",
                        "delete_routing_group_binding",
                        "routing_group_binding",
                        &binding_id,
                    )))
                }
                _ => Ok(None),
            }
        }
    }
}

/// Bump a group's version and snapshot the config it published.
///
/// The version step is [`RoutingHost::update_routing_group`] — same
/// expected-version compare as `PATCH`, so a concurrent edit is a `409` here
/// too. The snapshot write after it is a plain `data()` write and does not
/// invalidate anything.
async fn publish_routing_group<H: RoutingHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    group_id: &str,
) -> AdminRouteResult<ContractError> {
    if !state.data().has_routing_group_writer() {
        return Ok(Some(data_unavailable_response()));
    }
    let Some(group) = state
        .data()
        .find_routing_group(RoutingGroupLookupKey::Id(group_id))
        .await
        .map_err(data_layer_error)?
    else {
        return Ok(Some(not_found_response(format!(
            "routing group {group_id} not found"
        ))));
    };
    validate_config_json(&group.config_json)?;
    let latest_version = state
        .data()
        .list_routing_group_versions(group_id)
        .await
        .map_err(data_layer_error)?
        .into_iter()
        .map(|version| version.version)
        .max()
        .unwrap_or(0);
    let next_version = group.version.max(latest_version.saturating_add(1));
    let now = Utc::now();
    let Some(updated) = state
        .update_routing_group(
            group_id,
            UpdateRoutingGroupRecord {
                expected_version: Some(group.version),
                version: Some(next_version),
                updated_at: now,
                ..UpdateRoutingGroupRecord::default()
            },
        )
        .await?
    else {
        return Ok(Some(not_found_response(format!(
            "routing group {group_id} not found"
        ))));
    };
    let _ = state
        .data()
        .create_routing_group_version(CreateRoutingGroupVersionRecord {
            id: Uuid::new_v4().to_string(),
            group_id: group_id.to_string(),
            version: next_version,
            config_json: updated.config_json.clone(),
            created_at: now,
            created_by: None,
        })
        .await
        .map_err(data_layer_error)?;

    Ok(Some(attach_admin_audit_response(
        Json(routing_group_payload(&updated)).into_response(),
        "admin_routing_group_published",
        "publish_routing_group",
        "routing_group",
        group_id,
    )))
}

/// Resolve one group's policy against a synthetic request and report the patch
/// it would apply. Nothing is persisted.
async fn dry_run_routing_group<H: RoutingHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    group_id: &str,
    request_body: Option<&Bytes>,
) -> AdminRouteResult<ContractError> {
    let Some(group) = state
        .data()
        .find_routing_group(RoutingGroupLookupKey::Id(group_id))
        .await
        .map_err(data_layer_error)?
    else {
        return Ok(Some(not_found_response(format!(
            "routing group {group_id} not found"
        ))));
    };
    let payload = parse_json_body::<AdminRoutingDryRunRequest>(request_body)?;
    let requested_model = payload.model.trim();
    if requested_model.is_empty() {
        return Ok(Some(bad_request_response("model must not be empty")));
    }
    let resolved_model = payload
        .resolved_model
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(requested_model);
    let api_format = payload.api_format.trim();
    let headers_json = payload.headers.unwrap_or_else(|| json!({}));
    let mut header_map = header_map_from_value(&headers_json)?;
    let mut body = payload.body.unwrap_or_else(|| json!({}));
    let mut policy = resolve_gateway_routing_policy(GatewayRoutingPolicyInput {
        group_id: Some(group.id.as_str()),
        group_version: Some(group.version),
        group_config_json: &group.config_json,
        selection_source: "admin_dry_run",
        requested_model,
        resolved_model,
        api_format,
        user_id: payload.user_id.as_deref(),
        api_key_id: payload.api_key_id.as_deref(),
        headers: &headers_json,
        body: &body,
        phase: payload.phase.unwrap_or(RoutingRulePhase::ClientRequest),
    })?;
    policy.group_name = Some(group.name.clone());
    let patch_summary = patch_summary(&policy.mutation_plan);
    apply_routing_mutation_plan_to_request(&mut body, &mut header_map, &policy.mutation_plan)?;
    let mut trace = build_routing_trace_seed(&policy, api_format);
    trace.client_request_patch_summary = patch_summary.clone();

    Ok(Some(Json(json!({
        "group": routing_group_payload(&group),
        "policy": policy,
        "trace_seed": trace,
        "patch_summary": patch_summary,
        "mutated_body": body,
        "mutated_headers": header_map_payload(&header_map),
        "candidate_preview": {
            "status": "policy_only",
            "ranking_overlay": policy.ranking_overlay,
            "note": "full candidate preview is produced by runtime materialization once provider/key catalogs are enumerated"
        }
    })).into_response()))
}

// ---------------------------------------------------------------------------
// Path parsing
// ---------------------------------------------------------------------------

fn normalized_admin_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn routing_group_path_parts(path: &str) -> Option<(String, Option<String>)> {
    let suffix = path.strip_prefix(&(ROUTING_GROUPS_ROOT.to_string() + "/"))?;
    let mut parts = suffix.split('/');
    let group_id = parts.next()?.trim();
    if group_id.is_empty() {
        return None;
    }
    let suffix = parts.next().map(str::to_string);
    if parts.next().is_some() {
        return None;
    }
    Some((group_id.to_string(), suffix))
}

fn routing_binding_id_from_path(path: &str) -> Option<String> {
    let suffix = path.strip_prefix(&(ROUTING_BINDINGS_ROOT.to_string() + "/"))?;
    if suffix.trim().is_empty() || suffix.contains('/') {
        return None;
    }
    Some(suffix.to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        normalized_admin_path, routing_binding_id_from_path, routing_group_path_parts,
        ROUTING_BINDINGS_ROOT, ROUTING_GROUPS_ROOT,
    };

    #[test]
    fn trailing_slash_is_not_a_different_route() {
        assert_eq!(
            normalized_admin_path("/api/admin/routing/groups/"),
            ROUTING_GROUPS_ROOT
        );
        assert_eq!(normalized_admin_path(""), "/");
    }

    #[test]
    fn group_path_splits_id_from_suffix() {
        assert_eq!(
            routing_group_path_parts("/api/admin/routing/groups/g-1"),
            Some(("g-1".to_string(), None))
        );
        assert_eq!(
            routing_group_path_parts("/api/admin/routing/groups/g-1/versions"),
            Some(("g-1".to_string(), Some("versions".to_string())))
        );
        assert_eq!(
            routing_group_path_parts("/api/admin/routing/groups/g-1/versions/7"),
            None
        );
        assert_eq!(routing_group_path_parts(ROUTING_GROUPS_ROOT), None);
    }

    #[test]
    fn binding_path_rejects_nesting_and_blanks() {
        assert_eq!(
            routing_binding_id_from_path("/api/admin/routing/bindings/b-1"),
            Some("b-1".to_string())
        );
        assert_eq!(
            routing_binding_id_from_path("/api/admin/routing/bindings/"),
            None
        );
        assert_eq!(
            routing_binding_id_from_path("/api/admin/routing/bindings/b-1/x"),
            None
        );
        assert_eq!(routing_binding_id_from_path(ROUTING_BINDINGS_ROOT), None);
    }
}
