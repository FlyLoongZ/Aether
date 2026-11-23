use super::super::cache_route_helpers::{
    admin_monitoring_cache_model_mapping_provider_params_from_path,
    admin_monitoring_cache_model_name_from_path,
};
use super::super::cache_store::{
    delete_admin_monitoring_namespaced_keys, list_admin_monitoring_namespaced_keys,
};
use crate::host::ObservabilityHost;
use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_domain_values::observability::monitoring::{
    admin_monitoring_bad_request_response,
    build_admin_monitoring_model_mapping_delete_model_success_response,
    build_admin_monitoring_model_mapping_delete_provider_success_response,
    build_admin_monitoring_model_mapping_delete_success_response,
};
use aether_contracts::ContractError;
use axum::{body::Body, response::Response};

pub async fn build_admin_monitoring_model_mapping_delete_response<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
) -> Result<Response<Body>, ContractError> {
    let mut raw_keys = list_admin_monitoring_namespaced_keys(state, "model:*").await?;
    raw_keys.extend(list_admin_monitoring_namespaced_keys(state, "global_model:*").await?);
    raw_keys.sort();
    raw_keys.dedup();
    let deleted_count = delete_admin_monitoring_namespaced_keys(state, &raw_keys).await?;

    Ok(build_admin_monitoring_model_mapping_delete_success_response(deleted_count))
}

pub async fn build_admin_monitoring_model_mapping_delete_model_response<
    H: ObservabilityHost + ?Sized,
>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some(model_name) =
        admin_monitoring_cache_model_name_from_path(&request_context.request_path)
    else {
        return Ok(admin_monitoring_bad_request_response("缺少 model_name"));
    };
    let candidate_keys = [
        format!("global_model:resolve:{model_name}"),
        format!("global_model:name:{model_name}"),
    ];
    let mut existing_keys = Vec::new();
    for key in candidate_keys {
        let matches = list_admin_monitoring_namespaced_keys(state, key.as_str()).await?;
        existing_keys.extend(matches);
    }
    existing_keys.sort();
    existing_keys.dedup();

    let deleted_count = delete_admin_monitoring_namespaced_keys(state, &existing_keys).await?;
    let deleted_keys = if deleted_count == 0 {
        Vec::new()
    } else {
        existing_keys
    };

    Ok(
        build_admin_monitoring_model_mapping_delete_model_success_response(
            model_name,
            deleted_keys,
        ),
    )
}

pub async fn build_admin_monitoring_model_mapping_delete_provider_response<
    H: ObservabilityHost + ?Sized,
>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
) -> Result<Response<Body>, ContractError> {
    let Some((provider_id, global_model_id)) =
        admin_monitoring_cache_model_mapping_provider_params_from_path(
            &request_context.request_path,
        )
    else {
        return Ok(admin_monitoring_bad_request_response(
            "缺少 provider_id 或 global_model_id",
        ));
    };
    let candidate_keys = [
        format!("model:provider_global:{provider_id}:{global_model_id}"),
        format!("model:provider_global:hits:{provider_id}:{global_model_id}"),
    ];
    let mut existing_keys = Vec::new();
    for key in candidate_keys {
        let matches = list_admin_monitoring_namespaced_keys(state, key.as_str()).await?;
        existing_keys.extend(matches);
    }
    existing_keys.sort();
    existing_keys.dedup();

    let _ = delete_admin_monitoring_namespaced_keys(state, &existing_keys).await?;

    Ok(
        build_admin_monitoring_model_mapping_delete_provider_success_response(
            provider_id,
            global_model_id,
            existing_keys,
        ),
    )
}
