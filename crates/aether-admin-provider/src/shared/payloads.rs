//! The request bodies every provider admin route deserializes.
//!
//! These are not internal to this family: the app still spells them from
//! `handlers/admin/request/**` and `handlers/admin/provider/**` modules that have not moved, and
//! its `shared` module is a re-export of this one, so those spellings did not change.
//!
//! Secrets stay redacted in `Debug`: `api_key`, `auth_config`, `proxy` and `fingerprint` print as
//! `[REDACTED]`, which the crate's own test pins. A `tracing` field of a whole request struct is
//! one careless `?request` away from being logged.

use super::patch::{deserialize_optional_f64_from_number_or_string, AdminTypedObjectPatch};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct AdminProviderKeyCreateRequest {
    #[serde(default)]
    pub api_formats: Option<Vec<String>>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub auth_type: Option<String>,
    #[serde(default)]
    pub auth_type_by_format: Option<serde_json::Value>,
    #[serde(default)]
    pub allow_auth_channel_mismatch_formats: Option<Option<Vec<String>>>,
    #[serde(default)]
    pub auth_config: Option<serde_json::Value>,
    pub name: String,
    #[serde(default)]
    pub rate_multipliers: Option<serde_json::Value>,
    #[serde(default)]
    pub internal_priority: Option<i32>,
    #[serde(default)]
    pub rpm_limit: Option<u32>,
    #[serde(default)]
    pub concurrent_limit: Option<i32>,
    #[serde(default)]
    pub allowed_models: Option<Vec<String>>,
    #[serde(default)]
    pub capabilities: Option<serde_json::Value>,
    #[serde(default)]
    pub cache_ttl_minutes: Option<i32>,
    #[serde(default)]
    pub max_probe_interval_minutes: Option<i32>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub auto_fetch_models: Option<bool>,
    #[serde(default)]
    pub locked_models: Option<Vec<String>>,
    #[serde(default)]
    pub model_include_patterns: Option<Vec<String>>,
    #[serde(default)]
    pub model_exclude_patterns: Option<Vec<String>>,
    #[serde(default)]
    pub fingerprint: Option<serde_json::Value>,
}

impl std::fmt::Debug for AdminProviderKeyCreateRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AdminProviderKeyCreateRequest")
            .field("api_formats", &self.api_formats)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("auth_type", &self.auth_type)
            .field(
                "auth_config",
                &self.auth_config.as_ref().map(|_| "[REDACTED]"),
            )
            .field("name", &self.name)
            .field("internal_priority", &self.internal_priority)
            .field("rpm_limit", &self.rpm_limit)
            .field("concurrent_limit", &self.concurrent_limit)
            .field("auto_fetch_models", &self.auto_fetch_models)
            .field(
                "fingerprint",
                &self.fingerprint.as_ref().map(|_| "[REDACTED]"),
            )
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
pub struct AdminProviderKeyUpdateRequest {
    #[serde(default)]
    pub api_formats: Option<Vec<String>>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub auth_type: Option<String>,
    #[serde(default)]
    pub auth_type_by_format: Option<serde_json::Value>,
    #[serde(default)]
    pub allow_auth_channel_mismatch_formats: Option<Vec<String>>,
    #[serde(default)]
    pub auth_config: Option<serde_json::Value>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub rate_multipliers: Option<serde_json::Value>,
    #[serde(default)]
    pub internal_priority: Option<i32>,
    #[serde(default)]
    pub global_priority_by_format: Option<serde_json::Value>,
    #[serde(default)]
    pub rpm_limit: Option<u32>,
    #[serde(default)]
    pub concurrent_limit: Option<i32>,
    #[serde(default)]
    pub allowed_models: Option<Vec<String>>,
    #[serde(default)]
    pub capabilities: Option<serde_json::Value>,
    #[serde(default)]
    pub cache_ttl_minutes: Option<i32>,
    #[serde(default)]
    pub max_probe_interval_minutes: Option<i32>,
    #[serde(default)]
    pub is_active: Option<bool>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub auto_fetch_models: Option<bool>,
    #[serde(default)]
    pub locked_models: Option<Vec<String>>,
    #[serde(default)]
    pub model_include_patterns: Option<Vec<String>>,
    #[serde(default)]
    pub model_exclude_patterns: Option<Vec<String>>,
    #[serde(default)]
    pub proxy: Option<serde_json::Value>,
    #[serde(default)]
    pub fingerprint: Option<serde_json::Value>,
}

impl std::fmt::Debug for AdminProviderKeyUpdateRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AdminProviderKeyUpdateRequest")
            .field("api_formats", &self.api_formats)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("auth_type", &self.auth_type)
            .field(
                "auth_config",
                &self.auth_config.as_ref().map(|_| "[REDACTED]"),
            )
            .field("name", &self.name)
            .field("internal_priority", &self.internal_priority)
            .field("rpm_limit", &self.rpm_limit)
            .field("concurrent_limit", &self.concurrent_limit)
            .field("is_active", &self.is_active)
            .field("auto_fetch_models", &self.auto_fetch_models)
            .field("proxy", &self.proxy.as_ref().map(|_| "[REDACTED]"))
            .field(
                "fingerprint",
                &self.fingerprint.as_ref().map(|_| "[REDACTED]"),
            )
            .finish_non_exhaustive()
    }
}

pub type AdminProviderKeyUpdatePatch = AdminTypedObjectPatch<AdminProviderKeyUpdateRequest>;

#[derive(Debug, Deserialize)]
pub struct AdminProviderKeyBatchUpdateRequest {
    pub key_ids: Vec<String>,
    pub patch: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct AdminProviderKeyBatchDeleteRequest {
    pub ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct AdminProviderQuotaRefreshRequest {
    #[serde(default)]
    pub key_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct AdminCodexResetCreditConsumeRequest {
    pub idempotency_key: String,
    pub expected_credential_generation: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct AdminProviderCreateRequest {
    pub name: String,
    #[serde(default)]
    pub routing_group_id: Option<String>,
    #[serde(default)]
    pub provider_type: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub billing_type: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_f64_from_number_or_string"
    )]
    pub monthly_quota_usd: Option<f64>,
    #[serde(default)]
    pub quota_reset_day: Option<u64>,
    #[serde(default)]
    pub quota_last_reset_at: Option<String>,
    #[serde(default)]
    pub quota_expires_at: Option<String>,
    #[serde(default)]
    pub provider_priority: Option<i32>,
    #[serde(default)]
    pub keep_priority_on_conversion: Option<bool>,
    #[serde(default)]
    pub codex_fingerprint_convergence_enabled: Option<bool>,
    #[serde(default)]
    pub upstream_http_mode: Option<String>,
    #[serde(default)]
    pub responses_websocket_enabled: Option<bool>,
    #[serde(default)]
    pub is_active: Option<bool>,
    #[serde(default)]
    pub concurrent_limit: Option<i32>,
    #[serde(default)]
    pub max_retries: Option<i32>,
    #[serde(default)]
    pub max_transfer_count: Option<i64>,
    #[serde(default)]
    pub max_transfer_timeout_seconds: Option<i64>,
    #[serde(default)]
    pub proxy: Option<serde_json::Value>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_f64_from_number_or_string"
    )]
    pub stream_first_byte_timeout: Option<f64>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_f64_from_number_or_string"
    )]
    pub request_timeout: Option<f64>,
    #[serde(default)]
    pub pool_advanced: Option<serde_json::Value>,
    #[serde(default)]
    pub claude_code_advanced: Option<serde_json::Value>,
    #[serde(default)]
    pub failover_rules: Option<serde_json::Value>,
    #[serde(default)]
    pub config: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct AdminProviderUpdateRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub provider_type: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub website: Option<String>,
    #[serde(default)]
    pub billing_type: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_f64_from_number_or_string"
    )]
    pub monthly_quota_usd: Option<f64>,
    #[serde(default)]
    pub quota_reset_day: Option<u64>,
    #[serde(default)]
    pub quota_last_reset_at: Option<String>,
    #[serde(default)]
    pub quota_expires_at: Option<String>,
    #[serde(default)]
    pub provider_priority: Option<i32>,
    #[serde(default)]
    pub keep_priority_on_conversion: Option<bool>,
    #[serde(default)]
    pub codex_fingerprint_convergence_enabled: Option<bool>,
    #[serde(default)]
    pub upstream_http_mode: Option<String>,
    #[serde(default)]
    pub responses_websocket_enabled: Option<bool>,
    #[serde(default)]
    pub is_active: Option<bool>,
    #[serde(default)]
    pub concurrent_limit: Option<i32>,
    #[serde(default)]
    pub max_retries: Option<i32>,
    #[serde(default)]
    pub max_transfer_count: Option<i64>,
    #[serde(default)]
    pub max_transfer_timeout_seconds: Option<i64>,
    #[serde(default)]
    pub proxy: Option<serde_json::Value>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_f64_from_number_or_string"
    )]
    pub stream_first_byte_timeout: Option<f64>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_f64_from_number_or_string"
    )]
    pub request_timeout: Option<f64>,
    #[serde(default)]
    pub pool_advanced: Option<serde_json::Value>,
    #[serde(default)]
    pub claude_code_advanced: Option<serde_json::Value>,
    #[serde(default)]
    pub failover_rules: Option<serde_json::Value>,
    #[serde(default)]
    pub enable_format_conversion: Option<bool>,
    #[serde(default)]
    pub config: Option<serde_json::Value>,
}

pub type AdminProviderUpdatePatch = AdminTypedObjectPatch<AdminProviderUpdateRequest>;

pub const KIRO_USAGE_LIMITS_PATH: &str = "/getUsageLimits";
pub const KIRO_USAGE_SDK_VERSION: &str = "1.0.0";
pub const OAUTH_ACCOUNT_BLOCK_PREFIX: &str = "[ACCOUNT_BLOCK] ";
/// Unconditional, unlike in the app.
///
/// `cfg(test)` does not cross a crate boundary, so the app's own test-mode imports could not
/// name them. A constant string has no behaviour to gate.
pub const OAUTH_REFRESH_FAILED_PREFIX: &str = "[REFRESH_FAILED] ";
pub const OAUTH_EXPIRED_PREFIX: &str = "[OAUTH_EXPIRED] ";

#[derive(Debug, Deserialize)]
pub struct AdminProviderModelCreateRequest {
    pub provider_model_name: String,
    #[serde(default)]
    pub provider_model_mappings: Option<serde_json::Value>,
    pub global_model_id: String,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_f64_from_number_or_string"
    )]
    pub price_per_request: Option<f64>,
    #[serde(default)]
    pub tiered_pricing: Option<serde_json::Value>,
    #[serde(default)]
    pub supports_vision: Option<bool>,
    #[serde(default)]
    pub supports_function_calling: Option<bool>,
    #[serde(default)]
    pub supports_streaming: Option<bool>,
    #[serde(default)]
    pub supports_extended_thinking: Option<bool>,
    #[serde(default)]
    pub supports_image_generation: Option<bool>,
    #[serde(default)]
    pub is_active: Option<bool>,
    #[serde(default)]
    pub config: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct AdminProviderModelUpdateRequest {
    #[serde(default)]
    pub provider_model_name: Option<String>,
    #[serde(default)]
    pub provider_model_mappings: Option<serde_json::Value>,
    #[serde(default)]
    pub global_model_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_f64_from_number_or_string"
    )]
    pub price_per_request: Option<f64>,
    #[serde(default)]
    pub tiered_pricing: Option<serde_json::Value>,
    #[serde(default)]
    pub supports_vision: Option<bool>,
    #[serde(default)]
    pub supports_function_calling: Option<bool>,
    #[serde(default)]
    pub supports_streaming: Option<bool>,
    #[serde(default)]
    pub supports_extended_thinking: Option<bool>,
    #[serde(default)]
    pub supports_image_generation: Option<bool>,
    #[serde(default)]
    pub is_active: Option<bool>,
    #[serde(default)]
    pub is_available: Option<bool>,
    #[serde(default)]
    pub config: Option<serde_json::Value>,
}

pub type AdminProviderModelUpdatePatch = AdminTypedObjectPatch<AdminProviderModelUpdateRequest>;

#[derive(Debug, Deserialize)]
pub struct AdminBatchAssignGlobalModelsRequest {
    pub global_model_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct AdminImportProviderModelsRequest {
    pub model_ids: Vec<String>,
    #[serde(default)]
    pub tiered_pricing: Option<serde_json::Value>,
    #[serde(
        default,
        deserialize_with = "deserialize_optional_f64_from_number_or_string"
    )]
    pub price_per_request: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::{
        AdminCodexResetCreditConsumeRequest, AdminProviderKeyCreateRequest,
        AdminProviderKeyUpdateRequest,
    };

    #[test]
    fn provider_key_request_debug_output_redacts_authorization_material() {
        let create = serde_json::from_value::<AdminProviderKeyCreateRequest>(serde_json::json!({
            "name": "key",
            "api_key": "create-api-key-canary",
            "auth_config": {"refresh_token": "create-refresh-token-canary"},
            "fingerprint": {"device_id": "create-device-canary"}
        }))
        .expect("create request should deserialize");
        let update = serde_json::from_value::<AdminProviderKeyUpdateRequest>(serde_json::json!({
            "api_key": "update-api-key-canary",
            "auth_config": {"refresh_token": "update-refresh-token-canary"},
            "proxy": {"password": "update-proxy-canary"},
            "fingerprint": {"device_id": "update-device-canary"}
        }))
        .expect("update request should deserialize");

        let create_debug = format!("{create:?}");
        let update_debug = format!("{update:?}");
        assert!(create_debug.contains("[REDACTED]"));
        assert!(update_debug.contains("[REDACTED]"));
        for secret in [
            "create-api-key-canary",
            "create-refresh-token-canary",
            "create-device-canary",
        ] {
            assert!(
                !create_debug.contains(secret),
                "create debug leaked {secret}"
            );
        }
        for secret in [
            "update-api-key-canary",
            "update-refresh-token-canary",
            "update-proxy-canary",
            "update-device-canary",
        ] {
            assert!(
                !update_debug.contains(secret),
                "update debug leaked {secret}"
            );
        }
    }

    #[test]
    fn codex_reset_credit_consume_requires_an_explicit_credential_generation() {
        assert!(
            serde_json::from_value::<AdminCodexResetCreditConsumeRequest>(
                serde_json::json!({"idempotency_key":"reset-old-client"}),
            )
            .is_err()
        );

        let legacy_account =
            serde_json::from_value::<AdminCodexResetCreditConsumeRequest>(serde_json::json!({
                "idempotency_key":"reset-legacy-account",
                "expected_credential_generation":null,
            }))
            .expect("explicit null should fence an account without a generation");
        assert!(legacy_account.expected_credential_generation.is_null());

        let generated_account =
            serde_json::from_value::<AdminCodexResetCreditConsumeRequest>(serde_json::json!({
                "idempotency_key":"reset-generated-account",
                "expected_credential_generation":"credential-v2",
            }))
            .expect("string generation should deserialize");
        assert_eq!(
            generated_account.expected_credential_generation,
            serde_json::json!("credential-v2")
        );
    }
}
