use super::dispatch::refresh_provider_pool_quota_locally;
use super::shared::provider_quota_refresh_endpoint_for_provider;
use super::shared::provider_type_supports_quota_refresh;
use crate::host::ProviderHost;
use crate::write::provider::reconcile_admin_fixed_provider_template_endpoints;
use aether_admin_api::AdminAppState;
use aether_contracts::{ContractError, ProxySnapshot};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogProvider,
};
use aether_gateway_handler_support::provider_key_auth::provider_key_is_oauth_managed;

#[cfg(test)]
pub fn provider_oauth_runtime_endpoint_for_provider(
    provider_type: &str,
    endpoints: &[StoredProviderCatalogEndpoint],
) -> Option<StoredProviderCatalogEndpoint> {
    select_provider_oauth_runtime_endpoint(provider_type, endpoints, false)
}

pub fn provider_oauth_maintenance_endpoint_for_provider(
    provider_type: &str,
    endpoints: &[StoredProviderCatalogEndpoint],
) -> Option<StoredProviderCatalogEndpoint> {
    select_provider_oauth_runtime_endpoint(provider_type, endpoints, true)
}

fn matching_endpoint<F>(
    endpoints: &[StoredProviderCatalogEndpoint],
    include_inactive: bool,
    predicate: F,
) -> Option<StoredProviderCatalogEndpoint>
where
    F: Fn(&StoredProviderCatalogEndpoint) -> bool,
{
    endpoints
        .iter()
        .find(|endpoint| endpoint.is_active && predicate(endpoint))
        .cloned()
        .or_else(|| {
            include_inactive.then(|| {
                endpoints
                    .iter()
                    .find(|endpoint| !endpoint.is_active && predicate(endpoint))
                    .cloned()
            })?
        })
}

fn select_provider_oauth_runtime_endpoint(
    provider_type: &str,
    endpoints: &[StoredProviderCatalogEndpoint],
    include_inactive: bool,
) -> Option<StoredProviderCatalogEndpoint> {
    let provider_type = provider_type.trim().to_ascii_lowercase();
    match provider_type.as_str() {
        "codex" => matching_endpoint(endpoints, include_inactive, |endpoint| {
            aether_ai_formats::api::is_openai_responses_format(&endpoint.api_format)
        }),
        "antigravity" => matching_endpoint(endpoints, include_inactive, |endpoint| {
            endpoint
                .api_format
                .trim()
                .eq_ignore_ascii_case("gemini:generate_content")
        }),
        "kiro" => matching_endpoint(endpoints, include_inactive, |endpoint| {
            endpoint
                .api_format
                .trim()
                .eq_ignore_ascii_case("claude:messages")
        })
        .or_else(|| matching_endpoint(endpoints, include_inactive, |_| true)),
        "claude_code" => matching_endpoint(endpoints, include_inactive, |endpoint| {
            endpoint
                .api_format
                .trim()
                .eq_ignore_ascii_case("claude:messages")
        }),
        "vertex_ai" => matching_endpoint(endpoints, include_inactive, |endpoint| {
            endpoint
                .api_format
                .trim()
                .eq_ignore_ascii_case("gemini:generate_content")
        }),
        _ => matching_endpoint(endpoints, include_inactive, |_| true),
    }
}

#[derive(Debug, Clone)]
pub struct ProviderOAuthRuntimeEndpoints {
    pub endpoints: Vec<StoredProviderCatalogEndpoint>,
    pub runtime_endpoint: Option<StoredProviderCatalogEndpoint>,
}

async fn resolve_provider_runtime_endpoints_with_selector<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    provider_type: &str,
    endpoint_selector: fn(
        &str,
        &[StoredProviderCatalogEndpoint],
        bool,
    ) -> Option<StoredProviderCatalogEndpoint>,
) -> Result<ProviderOAuthRuntimeEndpoints, ContractError> {
    let mut endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
        .await?;
    let mut runtime_endpoint = endpoint_selector(provider_type, &endpoints, true);
    if runtime_endpoint.is_none()
        && aether_provider_transport::provider_types::fixed_provider_template(
            &provider.provider_type,
        )
        .is_some()
        && state.data().has_provider_catalog_writer()
    {
        reconcile_admin_fixed_provider_template_endpoints(state, provider).await?;
        endpoints = state
            .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
            .await?;
        runtime_endpoint = endpoint_selector(provider_type, &endpoints, true);
    }

    Ok(ProviderOAuthRuntimeEndpoints {
        endpoints,
        runtime_endpoint,
    })
}

pub async fn resolve_provider_oauth_runtime_endpoints<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    provider_type: &str,
) -> Result<ProviderOAuthRuntimeEndpoints, ContractError> {
    resolve_provider_runtime_endpoints_with_selector(
        state,
        provider,
        provider_type,
        select_provider_oauth_runtime_endpoint,
    )
    .await
}

async fn resolve_provider_quota_runtime_endpoints<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    provider_type: &str,
) -> Result<ProviderOAuthRuntimeEndpoints, ContractError> {
    resolve_provider_runtime_endpoints_with_selector(
        state,
        provider,
        provider_type,
        provider_quota_refresh_endpoint_for_provider,
    )
    .await
}

pub async fn refresh_provider_oauth_account_state_after_update<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    key_id: &str,
    proxy_override: Option<&ProxySnapshot>,
) -> Result<(bool, Option<String>), ContractError> {
    let provider_type = provider.provider_type.trim().to_ascii_lowercase();
    if !provider_type_supports_quota_refresh(&provider_type) {
        return Ok((false, None));
    }

    let ProviderOAuthRuntimeEndpoints {
        runtime_endpoint, ..
    } = resolve_provider_quota_runtime_endpoints(state, provider, &provider_type).await?;
    let Some(endpoint) = runtime_endpoint else {
        return Ok((false, None));
    };
    let Some(key) = state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await?
        .into_iter()
        .next()
    else {
        return Ok((false, None));
    };
    if provider_type == "kiro" && !provider_key_is_oauth_managed(&key, provider_type.as_str()) {
        return Ok((false, None));
    }

    let payload = refresh_provider_pool_quota_locally(
        state,
        provider,
        &endpoint,
        &provider_type,
        vec![key],
        proxy_override.cloned(),
    )
    .await?;
    let Some(payload) = payload else {
        return Ok((false, None));
    };
    let success = payload
        .get("success")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let error = if success == 0 {
        payload
            .get("results")
            .and_then(serde_json::Value::as_array)
            .and_then(|results| results.first())
            .and_then(|value| value.get("message"))
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned)
    } else {
        None
    };
    Ok((true, error))
}

#[cfg(test)]
mod tests {
    use super::{
        provider_oauth_maintenance_endpoint_for_provider,
        provider_oauth_runtime_endpoint_for_provider,
    };
    use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint;

    fn endpoint(id: &str, api_format: &str, is_active: bool) -> StoredProviderCatalogEndpoint {
        StoredProviderCatalogEndpoint::new(
            id.to_string(),
            "provider-1".to_string(),
            api_format.to_string(),
            None,
            None,
            is_active,
        )
        .expect("endpoint should build")
    }

    #[test]
    fn vertex_oauth_runtime_never_falls_back_to_retired_claude_endpoint() {
        let endpoints = vec![endpoint("claude", "claude:messages", true)];

        assert!(provider_oauth_runtime_endpoint_for_provider("vertex_ai", &endpoints).is_none());
        assert!(
            provider_oauth_maintenance_endpoint_for_provider("vertex_ai", &endpoints).is_none()
        );

        let endpoints = vec![
            endpoint("claude", "claude:messages", true),
            endpoint("gemini", "gemini:generate_content", true),
        ];
        assert_eq!(
            provider_oauth_runtime_endpoint_for_provider("vertex_ai", &endpoints)
                .map(|endpoint| endpoint.id),
            Some("gemini".to_string())
        );
    }
}
