//! The five global-model writes: create, update, delete, batch-delete, assign.
//!
//! Ported from `handlers/admin/model/global_models/routes/core/writes.rs`. Each
//! route follows the same three steps — refuse with `503` when the data layer is
//! absent, refuse with `404` when the path/id does not resolve, then write — and
//! every successful write is audit-tagged through
//! [`ModelHost::attach_admin_audit_response`](crate::host::ModelHost::attach_admin_audit_response)
//! so the middleware can record it after the response is built.
//!
//! The batch routes are deliberately per-item: a batch of 100 ids where one is
//! missing answers `200` with `{"success_count": 99, "failed": [{"id": …, "error": "not found"}]}`,
//! which is what the console renders as a partial success.

use super::shared::{
    bad_request_response, current_datetime, global_model_missing_response,
    global_model_not_found_response, not_found_detail_response, parse_required_json_body,
    parse_required_json_value, require_json_object,
};
use crate::global::{build_admin_global_model_response, resolve_admin_global_model_by_id_or_err};
use crate::global_models::helpers::{
    build_admin_global_models_data_unavailable_response,
    ADMIN_GLOBAL_MODELS_DATA_UNAVAILABLE_DETAIL,
};
use crate::host::ModelHost;
use crate::routing::build_admin_assign_global_model_to_providers_payload;
use crate::shared::{
    admin_global_model_assign_to_providers_id, admin_global_model_id_from_path,
    is_admin_global_models_root, AdminBatchAssignToProvidersRequest, AdminBatchDeleteIdsRequest,
    AdminGlobalModelCreateRequest, AdminGlobalModelUpdatePatch,
};
use crate::write::{
    build_admin_global_model_create_record, build_admin_global_model_update_record,
};
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use axum::{
    body::{Body, Bytes},
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::collections::HashSet;

const MAX_ADMIN_GLOBAL_MODEL_BATCH_ITEMS: usize = 100;

/// Deduplicate a batch id list, keeping the raw value of a blank id so the
/// per-item failure can still name what the caller sent.
pub(crate) fn normalize_admin_global_model_batch_ids(
    ids: Vec<String>,
    field_name: &str,
) -> Result<Vec<String>, String> {
    if ids.len() > MAX_ADMIN_GLOBAL_MODEL_BATCH_ITEMS {
        return Err(format!(
            "{field_name} 最多 {MAX_ADMIN_GLOBAL_MODEL_BATCH_ITEMS} 个"
        ));
    }

    let mut seen = HashSet::with_capacity(ids.len());
    let mut normalized = Vec::with_capacity(ids.len());
    for id in ids {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            // Keep the original value so batch-delete retains its existing per-item failure.
            normalized.push(id);
            continue;
        }
        let trimmed = trimmed.to_string();
        if seen.insert(trimmed.clone()) {
            normalized.push(trimmed);
        }
    }
    Ok(normalized)
}

pub(super) async fn maybe_build_local_admin_global_models_write_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Option<Response<Body>>, ContractError>
where
    H: ModelHost,
{
    let Some(decision) = request_context.decision() else {
        return Ok(None);
    };

    if decision.route_family.as_deref() == Some("global_models_manage")
        && decision.route_kind.as_deref() == Some("create_global_model")
        && request_context.method() == http::Method::POST
        && is_admin_global_models_root(request_context.path())
    {
        return Ok(Some(
            build_create_global_model_response(state, request_body).await?,
        ));
    }

    if decision.route_family.as_deref() == Some("global_models_manage")
        && decision.route_kind.as_deref() == Some("update_global_model")
        && request_context.method() == http::Method::PATCH
    {
        return Ok(Some(
            build_update_global_model_response(state, request_context, request_body).await?,
        ));
    }

    if decision.route_family.as_deref() == Some("global_models_manage")
        && decision.route_kind.as_deref() == Some("delete_global_model")
        && request_context.method() == http::Method::DELETE
    {
        return Ok(Some(
            build_delete_global_model_response(state, request_context).await?,
        ));
    }

    if decision.route_family.as_deref() == Some("global_models_manage")
        && decision.route_kind.as_deref() == Some("batch_delete_global_models")
        && request_context.method() == http::Method::POST
        && request_context.path() == "/api/admin/models/global/batch-delete"
    {
        return Ok(Some(
            build_batch_delete_global_models_response(state, request_body).await?,
        ));
    }

    if decision.route_family.as_deref() == Some("global_models_manage")
        && decision.route_kind.as_deref() == Some("assign_to_providers")
        && request_context.method() == http::Method::POST
    {
        return Ok(Some(
            build_assign_to_providers_response(state, request_context, request_body).await?,
        ));
    }

    Ok(None)
}

async fn build_create_global_model_response<H>(
    state: &AdminAppState<'_, H>,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() || !state.data().has_global_model_writer() {
        return Ok(build_admin_global_models_data_unavailable_response());
    }
    let payload = match parse_required_json_body::<AdminGlobalModelCreateRequest>(request_body) {
        Ok(payload) => payload,
        Err(response) => return Ok(response),
    };
    let record = match build_admin_global_model_create_record(state.data(), payload).await {
        Ok(record) => record,
        Err(detail) => return Ok(bad_request_response(detail)),
    };

    Ok(match state.create_admin_global_model(&record).await? {
        Some(created) => state.attach_admin_audit_response(
            (
                http::StatusCode::CREATED,
                Json(build_admin_global_model_response(
                    &created,
                    current_datetime(),
                )),
            )
                .into_response(),
            "admin_global_model_created",
            "create_global_model",
            "global_model",
            &created.id,
        ),
        None => (
            http::StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "detail": ADMIN_GLOBAL_MODELS_DATA_UNAVAILABLE_DETAIL })),
        )
            .into_response(),
    })
}

async fn build_update_global_model_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() || !state.data().has_global_model_writer() {
        return Ok(build_admin_global_models_data_unavailable_response());
    }
    let Some(global_model_id) = admin_global_model_id_from_path(request_context.path()) else {
        return Ok(global_model_missing_response());
    };
    let existing =
        match resolve_admin_global_model_by_id_or_err(state.data(), &global_model_id).await {
            Ok(model) => model,
            Err(detail) => return Ok(not_found_detail_response(detail)),
        };

    let raw_value = match parse_required_json_value(request_body) {
        Ok(value) => value,
        Err(response) => return Ok(response),
    };
    let raw_payload = match require_json_object(&raw_value) {
        Ok(payload) => payload,
        Err(response) => return Ok(response),
    };
    let patch = match AdminGlobalModelUpdatePatch::from_object(raw_payload) {
        Ok(patch) => patch,
        Err(_) => return Ok(bad_request_response("请求体必须是合法的 JSON 对象")),
    };
    let record = match build_admin_global_model_update_record(&existing, patch) {
        Ok(record) => record,
        Err(detail) => return Ok(bad_request_response(detail)),
    };

    Ok(match state.update_admin_global_model(&record).await? {
        Some(updated) => state.attach_admin_audit_response(
            Json(build_admin_global_model_response(
                &updated,
                current_datetime(),
            ))
            .into_response(),
            "admin_global_model_updated",
            "update_global_model",
            "global_model",
            &updated.id,
        ),
        None => global_model_not_found_response(&existing.id),
    })
}

async fn build_delete_global_model_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() || !state.data().has_global_model_writer() {
        return Ok(build_admin_global_models_data_unavailable_response());
    }
    let Some(global_model_id) = admin_global_model_id_from_path(request_context.path()) else {
        return Ok(global_model_missing_response());
    };
    let existing =
        match resolve_admin_global_model_by_id_or_err(state.data(), &global_model_id).await {
            Ok(model) => model,
            Err(detail) => return Ok(not_found_detail_response(detail)),
        };
    if !state.delete_admin_global_model(&existing.id).await? {
        return Ok(global_model_not_found_response(&existing.id));
    }
    Ok(state.attach_admin_audit_response(
        http::StatusCode::NO_CONTENT.into_response(),
        "admin_global_model_deleted",
        "delete_global_model",
        "global_model",
        &existing.id,
    ))
}

async fn build_batch_delete_global_models_response<H>(
    state: &AdminAppState<'_, H>,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError>
where
    H: ModelHost,
{
    if !state.data().has_global_model_reader() || !state.data().has_global_model_writer() {
        return Ok(build_admin_global_models_data_unavailable_response());
    }
    let payload = match parse_required_json_body::<AdminBatchDeleteIdsRequest>(request_body) {
        Ok(payload) => payload,
        Err(response) => return Ok(response),
    };
    let ids = match normalize_admin_global_model_batch_ids(payload.ids, "ids") {
        Ok(ids) => ids,
        Err(detail) => return Ok(bad_request_response(detail)),
    };

    let mut success_count = 0usize;
    let mut failed = Vec::new();
    for id in ids {
        if id.trim().is_empty() {
            failed.push(json!({"id": id, "error": "not found"}));
            continue;
        }
        let Some(existing) = state
            .data()
            .get_admin_global_model_by_id(&id)
            .await
            .map_err(aether_admin_observability::host::data_layer_error)?
        else {
            failed.push(json!({"id": id, "error": "not found"}));
            continue;
        };
        if state.delete_admin_global_model(&existing.id).await? {
            success_count += 1;
        } else {
            failed.push(json!({"id": existing.id, "error": "delete failed"}));
        }
    }

    Ok(state.attach_admin_audit_response(
        Json(json!({
            "success_count": success_count,
            "failed": failed,
        }))
        .into_response(),
        "admin_global_models_batch_deleted",
        "batch_delete_global_models",
        "global_models_batch",
        "batch",
    ))
}

async fn build_assign_to_providers_response<H>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&Bytes>,
) -> Result<Response<Body>, ContractError>
where
    H: ModelHost,
{
    let Some(global_model_id) = admin_global_model_assign_to_providers_id(request_context.path())
    else {
        return Ok(global_model_missing_response());
    };
    let payload = match parse_required_json_body::<AdminBatchAssignToProvidersRequest>(request_body)
    {
        Ok(payload) => payload,
        Err(response) => return Ok(response),
    };
    let provider_ids =
        match normalize_admin_global_model_batch_ids(payload.provider_ids, "provider_ids") {
            Ok(provider_ids) => provider_ids,
            Err(detail) => return Ok(bad_request_response(detail)),
        };
    let payload: serde_json::Value = match build_admin_assign_global_model_to_providers_payload(
        state,
        &global_model_id,
        provider_ids,
        payload.create_models.unwrap_or(false),
    )
    .await
    {
        Ok(payload) => payload,
        Err(detail) => return Ok(bad_request_response(detail)),
    };

    Ok(state.attach_admin_audit_response(
        Json(payload).into_response(),
        "admin_global_model_assigned_to_providers",
        "assign_global_model_to_providers",
        "global_model",
        &global_model_id,
    ))
}

#[cfg(test)]
mod batch_boundary_tests {
    use super::{normalize_admin_global_model_batch_ids, MAX_ADMIN_GLOBAL_MODEL_BATCH_ITEMS};

    #[test]
    fn global_model_batch_ids_are_bounded_and_deduplicated() {
        assert_eq!(
            normalize_admin_global_model_batch_ids(
                vec![
                    "model-2".to_string(),
                    "model-1".to_string(),
                    " model-2 ".to_string(),
                    "   ".to_string(),
                ],
                "ids",
            )
            .expect("valid ids"),
            vec![
                "model-2".to_string(),
                "model-1".to_string(),
                "   ".to_string(),
            ]
        );
        assert!(normalize_admin_global_model_batch_ids(
            (0..=MAX_ADMIN_GLOBAL_MODEL_BATCH_ITEMS)
                .map(|index| format!("model-{index}"))
                .collect(),
            "ids",
        )
        .is_err());
        assert!(normalize_admin_global_model_batch_ids(
            (0..MAX_ADMIN_GLOBAL_MODEL_BATCH_ITEMS)
                .map(|index| format!("provider-{index}"))
                .collect(),
            "provider_ids",
        )
        .is_ok());
    }
}
