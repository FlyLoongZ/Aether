//! `/api/modules/user-status` and `/api/modules/auth-status`.
//!
//! The host is a generic (`state: &H where H: CatalogHost`), and the two registry
//! reads are `state.data()` calls. `state.read_system_config_json_value` is
//! `UsersHost`'s read.
//!
//! The payloads answer `ApiError` rather than `GatewayError`: the app's call site
//! turns the error into a response with `IntoResponse`, and
//! `aether_public_auth::ApiError` is the type both sides already share.

use aether_admin_billing::host::data_layer_error;
use aether_contracts::ContractError;
use aether_public_auth::{build_auth_error_response, ApiError};
use aether_system_config::{
    ldap_module_config_is_valid, module_available_from_env, system_config_bool,
};
use serde_json::json;

use super::module_switch::read_module_enabled;
use crate::CatalogHost;

#[derive(Clone, Copy)]
struct PublicAuthModuleDefinition {
    name: &'static str,
    display_name: &'static str,
    env_key: &'static str,
    default_available: bool,
}

const PUBLIC_AUTH_MODULE_DEFINITIONS: &[PublicAuthModuleDefinition] = &[
    PublicAuthModuleDefinition {
        name: "oauth",
        display_name: "OAuth 登录",
        env_key: "OAUTH_AVAILABLE",
        default_available: true,
    },
    PublicAuthModuleDefinition {
        name: "ldap",
        display_name: "LDAP 认证",
        env_key: "LDAP_AVAILABLE",
        default_available: true,
    },
];

// 只暴露用户页面需要的模块开关，不能复用含管理路由和配置的管理员响应。
const PUBLIC_USER_MODULES: &[(&str, &str)] = &[
    ("referral", "REFERRAL_AVAILABLE"),
    ("management_tokens", "MANAGEMENT_TOKENS_AVAILABLE"),
];

/// A catalogue read the public page cannot answer becomes the same opaque `500`
/// the app's `GatewayError::Internal` used to render.
fn internal_error(error: ContractError) -> ApiError {
    ApiError::from(build_auth_error_response(
        http::StatusCode::INTERNAL_SERVER_ERROR,
        error.to_string(),
        false,
    ))
}

pub async fn build_public_user_modules_status_payload<H>(
    state: &H,
) -> Result<serde_json::Value, ApiError>
where
    H: CatalogHost,
{
    let mut payload = serde_json::Map::new();
    for &(name, env_key) in PUBLIC_USER_MODULES {
        let available = module_available_from_env(env_key, true);
        let enabled = read_module_enabled(state, name, available)
            .await
            .map_err(internal_error)?;
        payload.insert(
            name.to_string(),
            json!({
                "name": name,
                "available": available,
                "enabled": enabled,
                "active": available && enabled,
            }),
        );
    }
    Ok(serde_json::Value::Object(payload))
}

pub fn oauth_module_config_is_valid(
    providers: &[aether_data_contracts::repository::auth_modules::StoredOAuthProviderModuleConfig],
) -> bool {
    !providers.is_empty()
        && providers.iter().all(|provider| {
            !provider.client_id.trim().is_empty()
                && provider
                    .client_secret_encrypted
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .is_some()
                && !provider.redirect_uri.trim().is_empty()
        })
}

pub async fn build_public_auth_modules_status_payload<H>(
    state: &H,
) -> Result<serde_json::Value, ApiError>
where
    H: CatalogHost,
{
    let oauth_providers = state
        .data()
        .list_enabled_oauth_module_providers()
        .await
        .map_err(data_layer_error)
        .map_err(internal_error)?;
    let ldap_config = state
        .data()
        .get_ldap_module_config()
        .await
        .map_err(data_layer_error)
        .map_err(internal_error)?;
    let oauth_active = oauth_module_config_is_valid(&oauth_providers);
    let ldap_active = ldap_module_config_is_valid(ldap_config.as_ref());

    let mut items = Vec::new();
    for module in PUBLIC_AUTH_MODULE_DEFINITIONS {
        if !module_available_from_env(module.env_key, module.default_available) {
            continue;
        }
        let enabled = state
            .read_system_config_json_value(&format!("module.{}.enabled", module.name))
            .await
            .ok()
            .flatten();
        let enabled = system_config_bool(enabled.as_ref(), false);
        let active = match module.name {
            "oauth" => enabled && oauth_active,
            "ldap" => enabled && ldap_active,
            _ => false,
        };
        items.push(json!({
            "name": module.name,
            "display_name": module.display_name,
            "active": active,
        }));
    }

    Ok(serde_json::Value::Array(items))
}
