use aether_admin_api::AdminAppState;
use aether_contracts::handler_values::masked_secret_display;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use aether_gateway_handler_support::provider_key_auth::{
    provider_key_auth_config_is_agent_identity, provider_key_auth_config_uses_header_authorization,
};

use crate::host::ObservabilityHost;

pub fn admin_monitoring_masked_user_api_key_prefix<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    record: &aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
) -> Option<String> {
    let projection =
        aether_system_config::open_auth_api_key_secret(state.secret_key_ring(), record).ok()?;
    Some(masked_secret_display(&projection.plaintext, 10, 4, "..."))
}

pub fn admin_monitoring_masked_provider_key_prefix<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key: &StoredProviderCatalogKey,
    provider_type: &str,
) -> Option<String> {
    match key.auth_type.trim() {
        "service_account" | "vertex_ai" => Some("[Service Account]".to_string()),
        "oauth" => {
            let auth_config =
                aether_gateway_handler_support::catalog::parse_catalog_auth_config_json(
                    state.secret_key_ring(),
                    key,
                );
            if provider_key_auth_config_is_agent_identity(provider_type, auth_config.as_ref()) {
                Some("[Agent Identity]".to_string())
            } else if provider_key_auth_config_uses_header_authorization(auth_config.as_ref()) {
                Some("[OAuth Header]".to_string())
            } else {
                Some("[OAuth Token]".to_string())
            }
        }
        _ => {
            let full_key = state.decrypt_provider_catalog_key_api_key(key)?;
            Some(masked_secret_display(&full_key, 8, 4, "***"))
        }
    }
}

pub fn admin_monitoring_cache_affinity_sort_value(value: Option<&serde_json::Value>) -> f64 {
    let Some(value) = value else {
        return 0.0;
    };
    if let Some(number) = value.as_f64() {
        return number;
    }
    if let Some(number) = value.as_i64() {
        return number as f64;
    }
    if let Some(number) = value.as_u64() {
        return number as f64;
    }
    if let Some(text) = value.as_str() {
        if let Ok(number) = text.parse::<f64>() {
            return number;
        }
        if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(text) {
            return parsed.timestamp() as f64;
        }
    }
    0.0
}
