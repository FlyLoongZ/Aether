//! Which provider types an admin may drive through provider-oauth at all.
//!
//! `is_fixed_provider_type_for_provider_oauth` answers whether a type's credentials are the
//! OAuth account rather than an operator-typed API key, re-exported from
//! `aether-provider-transport`, which owns the fixed-type list. `admin_provider_oauth_template`
//! returns the template for a type or `None`: `kiro` and `xai` are fixed types with no
//! browser-code template, so every `start` route says so instead of falling through.
//!
//! `build_admin_provider_oauth_supported_types_payload` answers `/provider-oauth/supported-types`
//! with the four capability booleans, read from the adapter rather than the template: a template
//! says how to authorize, an adapter which grants it takes. The backend-unavailable builder is
//! the `503` for a process with no provider-catalog reader.

use aether_provider_transport::provider_types::ProviderOAuthTemplate as AdminProviderOAuthTemplate;
use aether_provider_transport::provider_types::{
    provider_type_admin_oauth_template, provider_type_is_fixed_for_admin_oauth,
    ADMIN_PROVIDER_OAUTH_TEMPLATE_TYPES,
};
use axum::{body::Body, http, response::Response};
use serde_json::json;

use crate::oauth::errors::build_internal_control_error_response;
use crate::shared::support::ADMIN_PROVIDER_OAUTH_DATA_UNAVAILABLE_DETAIL;

pub fn is_fixed_provider_type_for_provider_oauth(provider_type: &str) -> bool {
    provider_type_is_fixed_for_admin_oauth(provider_type)
}

pub fn admin_provider_oauth_template(provider_type: &str) -> Option<AdminProviderOAuthTemplate> {
    provider_type_admin_oauth_template(provider_type)
}

pub fn build_admin_provider_oauth_supported_types_payload() -> Vec<serde_json::Value> {
    let service = aether_oauth::provider::ProviderOAuthService::with_builtin_adapters();
    ADMIN_PROVIDER_OAUTH_TEMPLATE_TYPES.iter().copied()
        .filter_map(admin_provider_oauth_template)
        .map(|template| {
            let capabilities = service
                .adapter(template.provider_type)
                .ok()
                .map(|adapter| adapter.capabilities());
            json!({
                "provider_type": template.provider_type,
                "display_name": template.display_name,
                "scopes": template.scopes,
                "redirect_uri": template.redirect_uri,
                "authorize_url": template.authorize_url,
                "token_url": template.token_url,
                "use_pkce": template.use_pkce,
                "supports_authorization_code": capabilities.as_ref().is_some_and(|value| value.supports_authorization_code),
                "supports_cookie_authorization": capabilities.as_ref().is_some_and(|value| value.supports_cookie_authorization),
                "supports_refresh_token_import": capabilities.as_ref().is_some_and(|value| value.supports_refresh_token_import),
                "supports_batch_import": capabilities.as_ref().is_some_and(|value| value.supports_batch_import),
            })
        })
        .collect()
}

pub fn build_admin_provider_oauth_backend_unavailable_response() -> Response<Body> {
    build_internal_control_error_response(
        http::StatusCode::SERVICE_UNAVAILABLE,
        ADMIN_PROVIDER_OAUTH_DATA_UNAVAILABLE_DETAIL,
    )
}
