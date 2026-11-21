use std::collections::BTreeMap;

use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogEndpoint;
use aether_provider_transport::xai::{
    insert_cli_identity_headers, XAI_CHAT_PROXY_BASE_URL, XAI_PROVIDER_TYPE,
};

use crate::capability::ProviderPoolCapabilities;
use crate::provider::{
    provider_pool_endpoint_format_matches, provider_pool_matching_endpoint, ProviderPoolAdapter,
};
use crate::quota_refresh::ProviderPoolQuotaRequestSpec;

pub const XAI_USER_PATH: &str = "/user";
pub const XAI_BILLING_PATH: &str = "/billing?format=credits";

#[derive(Debug, Clone, Default)]
pub struct XaiProviderPoolAdapter;

impl ProviderPoolAdapter for XaiProviderPoolAdapter {
    fn provider_type(&self) -> &'static str {
        XAI_PROVIDER_TYPE
    }

    fn capabilities(&self) -> ProviderPoolCapabilities {
        ProviderPoolCapabilities {
            plan_tier: true,
            quota_reset: true,
            quota_refresh: true,
        }
    }

    fn quota_refresh_endpoint(
        &self,
        endpoints: &[StoredProviderCatalogEndpoint],
        include_inactive: bool,
    ) -> Option<StoredProviderCatalogEndpoint> {
        provider_pool_matching_endpoint(endpoints, include_inactive, |endpoint| {
            provider_pool_endpoint_format_matches(endpoint, "openai:responses")
        })
        .or_else(|| provider_pool_matching_endpoint(endpoints, include_inactive, |_| true))
    }

    fn quota_refresh_missing_endpoint_message(&self) -> String {
        "找不到有效的 openai:responses 端点".to_string()
    }
}

pub fn build_xai_pool_user_request(
    key_id: &str,
    authorization: (String, String),
) -> ProviderPoolQuotaRequestSpec {
    build_xai_pool_request(
        format!("xai-user:{key_id}"),
        "xai:user",
        "user",
        XAI_USER_PATH,
        authorization,
        None,
    )
}

pub fn build_xai_pool_billing_request(
    key_id: &str,
    authorization: (String, String),
    user_id: Option<&str>,
) -> ProviderPoolQuotaRequestSpec {
    build_xai_pool_request(
        format!("xai-billing:{key_id}"),
        "xai:billing",
        "billing",
        XAI_BILLING_PATH,
        authorization,
        user_id,
    )
}

fn build_xai_pool_request(
    request_id: String,
    provider_api_format: &str,
    model_name: &str,
    path: &str,
    authorization: (String, String),
    user_id: Option<&str>,
) -> ProviderPoolQuotaRequestSpec {
    let mut headers = BTreeMap::from([
        (authorization.0, authorization.1),
        ("accept".to_string(), "application/json".to_string()),
    ]);
    insert_cli_identity_headers(&mut headers);
    if let Some(user_id) = user_id.map(str::trim).filter(|value| !value.is_empty()) {
        headers.insert("x-userid".to_string(), user_id.to_string());
    }

    ProviderPoolQuotaRequestSpec {
        request_id,
        provider_name: XAI_PROVIDER_TYPE.to_string(),
        quota_kind: XAI_PROVIDER_TYPE.to_string(),
        method: "GET".to_string(),
        url: format!("{}{path}", XAI_CHAT_PROXY_BASE_URL.trim_end_matches('/')),
        headers,
        content_type: None,
        json_body: None,
        client_api_format: "openai:responses".to_string(),
        provider_api_format: provider_api_format.to_string(),
        model_name: Some(model_name.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::{build_xai_pool_billing_request, build_xai_pool_user_request};
    use aether_provider_transport::xai::{
        XAI_CHAT_PROXY_BASE_URL, XAI_CLIENT_IDENTIFIER_VALUE, XAI_TOKEN_AUTH_VALUE,
    };

    #[test]
    fn user_and_billing_requests_pin_cli_chat_proxy_and_identity_headers() {
        let authorization = ("authorization".to_string(), "Bearer xai-access".to_string());
        let user = build_xai_pool_user_request("key-1", authorization.clone());
        let billing = build_xai_pool_billing_request("key-1", authorization, Some("user-42"));

        assert_eq!(
            user.url,
            format!("{}/user", XAI_CHAT_PROXY_BASE_URL.trim_end_matches('/'))
        );
        assert_eq!(
            billing.url,
            format!(
                "{}/billing?format=credits",
                XAI_CHAT_PROXY_BASE_URL.trim_end_matches('/')
            )
        );
        assert_eq!(
            user.headers.get("x-xai-token-auth").map(String::as_str),
            Some(XAI_TOKEN_AUTH_VALUE)
        );
        assert_eq!(
            user.headers
                .get("x-grok-client-identifier")
                .map(String::as_str),
            Some(XAI_CLIENT_IDENTIFIER_VALUE)
        );
        assert!(!user.headers.contains_key("x-userid"));
        assert_eq!(
            billing.headers.get("x-userid").map(String::as_str),
            Some("user-42")
        );
        assert_eq!(
            billing.headers.get("authorization").map(String::as_str),
            Some("Bearer xai-access")
        );
    }
}
