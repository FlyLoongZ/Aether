//! Code and refresh token → one token payload.
//!
//! Two shapes of "get me a token": the authorization-code half of the browser flow, whose
//! PKCE verifier comes from the stored state record; and the same exchange with a refresh
//! token, used by single and batch import, whose failure message is the normalized one.
//!
//! Each answers a rendered `400` whose `detail` the console shows verbatim, and the caller
//! returns it unchanged, so `Err(Response<Body>)` is already the answer to the request.
//!
//! The request runs through `aether_oauth::gateway::GatewayOAuthHttpExecutor` built from
//! `state.cloned_app()`, so it honours the resolved proxy, the body limits and the telemetry.

use aether_admin_api::AdminAppState;
use aether_contracts::ProxySnapshot;
use aether_oauth::gateway::GatewayOAuthHttpExecutor;
use aether_oauth::provider::providers::{
    AntigravityProviderOAuthAdapter, GenericProviderOAuthAdapter, ANTIGRAVITY_USER_INFO_URL,
};
use aether_oauth::provider::{ProviderOAuthService, ProviderOAuthTransportContext};
use aether_provider_transport::provider_types::ProviderOAuthTemplate as AdminProviderOAuthTemplate;
use axum::{body::Body, http, response::Response};
use std::sync::Arc;

use crate::oauth::errors::{
    build_internal_control_error_response, normalize_provider_oauth_refresh_error_message,
};
use crate::oauth::host::ProviderOAuthHost;

fn provider_oauth_transport_error_detail(prefix: &str, _error: &str) -> String {
    prefix.to_string()
}

fn provider_oauth_exchange_context(
    provider_type: &str,
    proxy: Option<ProxySnapshot>,
) -> ProviderOAuthTransportContext {
    ProviderOAuthTransportContext {
        provider_id: String::new(),
        provider_type: provider_type.to_string(),
        endpoint_id: None,
        key_id: None,
        auth_type: Some("oauth".to_string()),
        decrypted_api_key: None,
        decrypted_auth_config: None,
        provider_config: None,
        endpoint_config: None,
        key_config: None,
        network: aether_oauth::network::OAuthNetworkContext::provider_operation(proxy),
    }
}

fn provider_oauth_service_for_template(
    template: AdminProviderOAuthTemplate,
    token_url: String,
    antigravity_user_info_url: String,
) -> Result<ProviderOAuthService, Response<Body>> {
    if template.provider_type.eq_ignore_ascii_case("antigravity") {
        let adapter = AntigravityProviderOAuthAdapter::default()
            .with_token_url_override(token_url)
            .with_user_info_url_override(antigravity_user_info_url);
        #[cfg(test)]
        let adapter = adapter.with_oauth_credentials_for_tests(
            "gateway-test-antigravity-client-id",
            "gateway-test-antigravity-client-secret",
        );
        return Ok(ProviderOAuthService::new().with_adapter(Arc::new(adapter)));
    }
    Ok(
        GenericProviderOAuthAdapter::for_provider_type(template.provider_type)
            .map(|adapter| adapter.with_token_url_override(token_url))
            .map(|adapter| ProviderOAuthService::new().with_adapter(Arc::new(adapter)))
            .ok_or_else(|| {
                build_internal_control_error_response(
                    http::StatusCode::BAD_REQUEST,
                    "该 Provider 不支持 OAuth 授权",
                )
            })
}

fn token_payload_from_provider_oauth_result(
    result: aether_oauth::provider::ProviderOAuthTokenSet,
) -> Result<serde_json::Value, Response<Body>> {
    result.token_set.raw_payload.ok_or_else(|| {
        build_internal_control_error_response(
            http::StatusCode::BAD_REQUEST,
            "token exchange 返回缺少 access_token",
        )
    })
}

pub async fn exchange_admin_provider_oauth_code<H: ProviderOAuthHost>(
    state: &AdminAppState<'_, H>,
    template: AdminProviderOAuthTemplate,
    code: &str,
    state_nonce: &str,
    pkce_verifier: Option<&str>,
    proxy: Option<ProxySnapshot>,
) -> Result<serde_json::Value, Response<Body>> {
    let token_url = state.provider_oauth_token_url(template.provider_type, template.token_url);
    let antigravity_user_info_url =
        state.provider_oauth_token_url("antigravity_user_info", ANTIGRAVITY_USER_INFO_URL);
    let service =
        provider_oauth_service_for_template(template, token_url, antigravity_user_info_url)?;
    let ctx = provider_oauth_exchange_context(template.provider_type, proxy);
    let executor = GatewayOAuthHttpExecutor::new(state.cloned_app());
    let result = service
        .exchange_code(&executor, &ctx, code, state_nonce, pkce_verifier)
        .await
        .map_err(|error| match error {
            aether_oauth::core::OAuthError::HttpStatus { .. } => {
                build_internal_control_error_response(
                    http::StatusCode::BAD_REQUEST,
                    "token exchange 失败",
                )
            }
            error => build_internal_control_error_response(
                http::StatusCode::BAD_REQUEST,
                provider_oauth_transport_error_detail("token exchange 失败", &error.to_string()),
            ),
        })?;
    token_payload_from_provider_oauth_result(result)
}

pub async fn exchange_admin_provider_oauth_refresh_token<H: ProviderOAuthHost>(
    state: &AdminAppState<'_, H>,
    template: AdminProviderOAuthTemplate,
    refresh_token: &str,
    proxy: Option<ProxySnapshot>,
) -> Result<serde_json::Value, Response<Body>> {
    let token_url = state.provider_oauth_token_url(template.provider_type, template.token_url);
    let antigravity_user_info_url =
        state.provider_oauth_token_url("antigravity_user_info", ANTIGRAVITY_USER_INFO_URL);
    let service =
        provider_oauth_service_for_template(template, token_url, antigravity_user_info_url)?;
    let ctx = provider_oauth_exchange_context(template.provider_type, proxy);
    let executor = GatewayOAuthHttpExecutor::new(state.cloned_app());
    let input = aether_oauth::provider::ProviderOAuthImportInput {
        provider_type: template.provider_type.to_string(),
        name: None,
        refresh_token: Some(refresh_token.to_string()),
        raw_credentials: None,
        network: ctx.network.clone(),
    };
    let result = service
        .import_credentials(&executor, &ctx, input)
        .await
        .map_err(|error| match error {
            aether_oauth::core::OAuthError::HttpStatus {
                status_code,
                body_excerpt,
            } => {
                let reason = normalize_provider_oauth_refresh_error_message(
                    Some(status_code),
                    Some(&body_excerpt),
                );
                build_internal_control_error_response(
                    http::StatusCode::BAD_REQUEST,
                    format!("Refresh Token 验证失败: {reason}"),
                )
            }
            error => build_internal_control_error_response(
                http::StatusCode::BAD_REQUEST,
                provider_oauth_transport_error_detail(
                    "Refresh Token 验证失败: token exchange 失败",
                    &error.to_string(),
                ),
            ),
        })?;
    Ok(
        token_payload_from_provider_oauth_result(result).map_err(|_| {
            build_internal_control_error_response(
                http::StatusCode::BAD_REQUEST,
                "token refresh 返回缺少 access_token",
            )
        })?,
    )
}

#[cfg(test)]
mod tests {
    use super::provider_oauth_transport_error_detail;

    #[test]
    fn provider_oauth_transport_error_does_not_reflect_network_details() {
        let detail = provider_oauth_transport_error_detail(
            "token exchange 失败",
            "request failed for https://user:pass@example.test/token?secret=value authorization=Bearer upstream-secret",
        );

        assert_eq!(detail, "token exchange 失败");
        assert!(!detail.contains("upstream-secret"));
        assert!(!detail.contains("user:pass"));
    }
}
