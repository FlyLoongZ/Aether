use aether_admin_api::{AdminAppState, AdminRequestContext};
use aether_contracts::ContractError;
use aether_data_contracts::repository::{
    provider_catalog::StoredProviderCatalogEndpoint,
    usage::{StoredRequestUsageAudit, UsageBodyField},
};
use aether_domain_values::observability::usage::{
    admin_usage_bad_request_response, admin_usage_data_unavailable_response,
    ADMIN_USAGE_DATA_UNAVAILABLE_DETAIL,
};
use axum::{
    body::Body,
    http,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

use crate::host::ObservabilityHost;

pub(super) fn admin_usage_id_from_detail_path(request_path: &str) -> Option<String> {
    aether_domain_values::observability::usage::admin_usage_id_from_detail_path(request_path)
}

pub(super) fn admin_usage_id_from_action_path(request_path: &str, action: &str) -> Option<String> {
    aether_domain_values::observability::usage::admin_usage_id_from_action_path(
        request_path,
        action,
    )
}

#[derive(Debug, Default, serde::Deserialize)]
struct AdminUsageReplayRequest {
    #[serde(default, alias = "target_provider_id")]
    provider_id: Option<String>,
    #[serde(default, alias = "target_endpoint_id")]
    endpoint_id: Option<String>,
    #[serde(default, alias = "target_api_key_id")]
    api_key_id: Option<String>,
    #[serde(default)]
    body_override: Option<serde_json::Value>,
}

pub(super) fn admin_usage_resolve_request_capture_body(
    item: &StoredRequestUsageAudit,
    body_override: Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    aether_domain_values::observability::usage::admin_usage_resolve_request_capture_body(
        item,
        body_override,
    )
}

/// Resolves the body an admin view shows for one side.
///
/// Bodies live in the accounting row itself, so this is a local read: there is no
/// external reference to follow and no second storage to fall back to.
pub(super) fn admin_usage_resolve_body_value(
    item: &StoredRequestUsageAudit,
    field: UsageBodyField,
) -> Option<Value> {
    item.body_value(field)
}

pub(super) fn admin_usage_resolve_request_capture_body_for_item(
    item: &StoredRequestUsageAudit,
    body_override: Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    if let Some(body_override) = body_override {
        return Some(body_override);
    }
    if let Some(body) = admin_usage_resolve_body_value(item, UsageBodyField::RequestBody) {
        return Some(body);
    }
    admin_usage_resolve_request_capture_body(item, None)
}

pub(super) fn build_admin_usage_curl_response(
    item: &StoredRequestUsageAudit,
    url: Option<String>,
    headers_json: Option<Value>,
    headers: &BTreeMap<String, String>,
    body: Option<&Value>,
) -> Response<Body> {
    aether_domain_values::observability::usage::build_admin_usage_curl_response(
        item,
        url,
        headers_json,
        headers,
        body,
    )
}

pub(super) fn build_admin_usage_detail_payload(
    item: &StoredRequestUsageAudit,
    users_by_id: &BTreeMap<String, aether_data_contracts::repository::users::StoredUserSummary>,
    api_key_names: &BTreeMap<String, String>,
    auth_user_reader_available: bool,
    auth_api_key_reader_available: bool,
    provider_key_name: Option<&str>,
    include_bodies: bool,
    request_body: Option<Value>,
    default_headers: &BTreeMap<String, String>,
) -> Value {
    aether_domain_values::observability::usage::build_admin_usage_detail_payload(
        item,
        users_by_id,
        api_key_names,
        auth_user_reader_available,
        auth_api_key_reader_available,
        provider_key_name,
        include_bodies,
        request_body,
        default_headers,
    )
}

pub(super) fn build_admin_usage_replay_plan_response(
    item: &StoredRequestUsageAudit,
    target_provider: &aether_data_contracts::repository::provider_catalog::StoredProviderCatalogProvider,
    target_endpoint: &StoredProviderCatalogEndpoint,
    target_api_key_id: Option<String>,
    request_body: Option<Value>,
    url: &str,
    headers: &BTreeMap<String, String>,
    same_provider: bool,
    same_endpoint: bool,
) -> Response<Body> {
    aether_domain_values::observability::usage::build_admin_usage_replay_plan_response(
        item,
        target_provider,
        target_endpoint,
        target_api_key_id,
        request_body,
        url,
        headers,
        same_provider,
        same_endpoint,
    )
}

pub async fn build_admin_usage_replay_response<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    request_context: &AdminRequestContext<'_>,
    request_body: Option<&axum::body::Bytes>,
) -> Result<Response<Body>, ContractError> {
    if !state.has_usage_reader() || !state.has_provider_catalog_reader() {
        return Ok(admin_usage_data_unavailable_response(
            ADMIN_USAGE_DATA_UNAVAILABLE_DETAIL,
        ));
    }

    let Some(usage_id) = admin_usage_id_from_action_path(&request_context.request_path, "/replay")
    else {
        return Ok(admin_usage_bad_request_response("usage_id 无效"));
    };

    let payload = match request_body {
        Some(body) if !body.is_empty() => {
            serde_json::from_slice::<AdminUsageReplayRequest>(body).unwrap_or_default()
        }
        _ => AdminUsageReplayRequest::default(),
    };

    let Some(item) = state
        .find_request_usage_by_id(&usage_id)
        .await
        .map_err(crate::data_layer_error)?
    else {
        return Ok((
            http::StatusCode::NOT_FOUND,
            Json(json!({ "detail": "Usage record not found" })),
        )
            .into_response());
    };

    let target_provider_id = payload
        .provider_id
        .clone()
        .or_else(|| item.provider_id.clone())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let Some(target_provider_id) = target_provider_id else {
        return Ok(admin_usage_bad_request_response(
            "Replay target provider is unavailable",
        ));
    };
    let Some(target_provider) = state
        .read_provider_catalog_providers_by_ids(std::slice::from_ref(&target_provider_id))
        .await?
        .into_iter()
        .next()
    else {
        return Ok((
            http::StatusCode::NOT_FOUND,
            Json(json!({ "detail": format!("Provider {target_provider_id} 不存在") })),
        )
            .into_response());
    };

    let requested_endpoint_id = payload
        .endpoint_id
        .clone()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let target_endpoint = if let Some(endpoint_id) = requested_endpoint_id.clone() {
        let Some(endpoint) = state
            .read_provider_catalog_endpoints_by_ids(std::slice::from_ref(&endpoint_id))
            .await?
            .into_iter()
            .next()
        else {
            return Ok((
                http::StatusCode::NOT_FOUND,
                Json(json!({ "detail": format!("Endpoint {endpoint_id} 不存在") })),
            )
                .into_response());
        };
        if endpoint.provider_id != target_provider.id {
            return Ok(admin_usage_bad_request_response(
                "Target endpoint does not belong to the target provider",
            ));
        }
        endpoint
    } else {
        let preferred_endpoint_id = item
            .provider_endpoint_id
            .clone()
            .filter(|_| item.provider_id.as_deref() == Some(target_provider.id.as_str()));
        if let Some(endpoint_id) = preferred_endpoint_id {
            if let Some(endpoint) = state
                .read_provider_catalog_endpoints_by_ids(std::slice::from_ref(&endpoint_id))
                .await?
                .into_iter()
                .find(|endpoint| endpoint.provider_id == target_provider.id)
            {
                endpoint
            } else {
                let endpoints = state
                    .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(
                        &target_provider.id,
                    ))
                    .await?;
                let preferred_api_format = item
                    .endpoint_api_format
                    .as_deref()
                    .or(item.api_format.as_deref())
                    .unwrap_or_default();
                endpoints
                    .iter()
                    .find(|endpoint| {
                        endpoint.is_active && endpoint.api_format == preferred_api_format
                    })
                    .cloned()
                    .or_else(|| {
                        endpoints
                            .iter()
                            .find(|endpoint| endpoint.is_active)
                            .cloned()
                    })
                    .or_else(|| endpoints.into_iter().next())
                    .ok_or_else(|| {
                        ContractError::Internal("target provider has no endpoints".to_string())
                    })?
            }
        } else {
            let endpoints = state
                .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(
                    &target_provider.id,
                ))
                .await?;
            let preferred_api_format = item
                .endpoint_api_format
                .as_deref()
                .or(item.api_format.as_deref())
                .unwrap_or_default();
            endpoints
                .iter()
                .find(|endpoint| endpoint.is_active && endpoint.api_format == preferred_api_format)
                .cloned()
                .or_else(|| {
                    endpoints
                        .iter()
                        .find(|endpoint| endpoint.is_active)
                        .cloned()
                })
                .or_else(|| endpoints.into_iter().next())
                .ok_or_else(|| {
                    ContractError::Internal("target provider has no endpoints".to_string())
                })?
        }
    };

    let same_provider = item.provider_id.as_deref() == Some(target_provider.id.as_str());
    let same_endpoint = item.provider_endpoint_id.as_deref() == Some(target_endpoint.id.as_str());
    let request_body =
        admin_usage_resolve_request_capture_body_for_item(&item, payload.body_override);

    let url = admin_usage_curl_url(&target_endpoint, &item);
    let headers = admin_usage_curl_headers();
    Ok(build_admin_usage_replay_plan_response(
        &item,
        &target_provider,
        &target_endpoint,
        payload.api_key_id.or(item.provider_api_key_id.clone()),
        request_body,
        &url,
        &headers,
        same_provider,
        same_endpoint,
    ))
}

pub(super) fn admin_usage_headers_from_value(
    value: &serde_json::Value,
) -> Option<BTreeMap<String, String>> {
    aether_domain_values::observability::usage::admin_usage_headers_from_value(value)
}

pub(super) fn admin_usage_curl_headers() -> BTreeMap<String, String> {
    aether_domain_values::observability::usage::admin_usage_curl_headers()
}

/// The URL a replay would hit, derived from the endpoint and the recorded format.
///
/// Pure: the app reached these builders through four one-line `AppState`
/// wrappers over `aether-provider-transport`'s `url` module, so the crate calls
/// that module directly and the host never learns about it.
pub fn admin_usage_curl_url(
    endpoint: &StoredProviderCatalogEndpoint,
    item: &StoredRequestUsageAudit,
) -> String {
    let api_format = item
        .endpoint_api_format
        .as_deref()
        .or(item.api_format.as_deref())
        .unwrap_or(endpoint.api_format.as_str());

    if let Some(custom_path) = endpoint
        .custom_path
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        return aether_provider_transport::url::build_passthrough_path_url(
            &endpoint.base_url,
            custom_path,
            None,
            &[],
        )
        .unwrap_or_else(|| endpoint.base_url.clone());
    }

    match api_format {
        value if value.starts_with("claude:") => {
            aether_provider_transport::url::build_claude_messages_url(&endpoint.base_url, None)
        }
        value if value.starts_with("gemini:") => {
            aether_provider_transport::url::build_gemini_content_url(
                &endpoint.base_url,
                item.target_model.as_deref().unwrap_or(item.model.as_str()),
                item.is_stream,
                None,
            )
            .unwrap_or_else(|| endpoint.base_url.clone())
        }
        value if value.starts_with("openai:") => {
            aether_provider_transport::url::build_openai_chat_url(&endpoint.base_url, None)
        }
        _ => endpoint.base_url.clone(),
    }
}

#[cfg(test)]
mod tests {
    use aether_data_contracts::repository::usage::{BodyEncoding, CapturedBody};
    use serde_json::json;

    #[test]
    fn stored_bytes_are_read_back_without_a_second_storage_lookup() {
        let body =
            CapturedBody::from_bytes(b"{\"messages\":[]}".to_vec(), BodyEncoding::Json, false);

        assert_eq!(body.as_json_value(), Some(json!({"messages": []})));
    }
}
