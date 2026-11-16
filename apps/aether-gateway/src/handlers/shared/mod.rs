//! The gateway's answers to the ports its extracted helper crates declare.
//!
//! This module used to hold the helper implementations themselves. They now live
//! in two leaf crates, and what is left here is the boundary:
//!
//! - **`aether-system-config`** owns the config reads and the destination-bound
//!   secret envelope stack. Its six ports are implemented on [`AppState`] below;
//!   every method delegates straight through and narrows `GatewayError` to
//!   `ContractError` at the edge.
//! - **`aether-gateway-handler-support`** owns the handler-facing helpers:
//!   provider-key projection, the direct payment gateways, the admin proxy
//!   response shape, the body-buffering decision, and the value-level pieces
//!   those handlers keep re-deriving. It answers its one host port,
//!   `PaymentDirectHost`, here too.
//!
//! Everything the rest of the app addresses as `crate::handlers::shared::…` is
//! re-exported below, so no call site had to learn a new path.
//!
//! The four modules that stay beside this file are the ones that are *not*
//! handler support:
//!
//! - `provider_pool.rs` re-exports `crate::handlers::admin::provider::{pool,shared}`,
//!   so it cannot move below the app without dragging the admin tree with it.
//! - `usage_stats.rs` re-exports `crate::admin_api`, which is the admin handler
//!   tree's public door.
//! - `proxy_execution_path.rs` reads the `x-aether-execution-path` vocabulary from
//!   `crate::constants`, which the middleware that writes those headers also
//!   owns.
//! - `module_status.rs` names the app's module registry (`backup`,
//!   `system_features`, `important_notification`) and the notification crate's
//!   config keys.
//!
//! Two more things stay because they need host state that is not a port: the
//! admin audit attach (`crate::audit` owns the writer), and the
//! `GatewayError`-shaped `decrypt_or_migrate_*` wrappers whose call sites match on
//! the app's error type.

mod module_status;
pub(crate) mod provider_pool;
mod proxy_execution_path;
mod usage_stats;

pub(crate) use self::module_status::{read_module_enabled, REFERRAL_ENABLED_CONFIG_KEY};
pub(crate) use self::proxy_execution_path::resolve_local_proxy_execution_path;
pub(crate) use self::usage_stats::{
    admin_stats_bad_request_response, parse_bounded_u32, round_to, sample_interval_timeline,
    AdminStatsTimeRange,
};

// ---------------------------------------------------------------------------
// `aether-gateway-handler-support` re-exports
// ---------------------------------------------------------------------------

pub(crate) use aether_gateway_handler_support::admin_proxy::{
    build_admin_proxy_auth_required_response, build_admin_route_not_found_response,
    build_unhandled_admin_proxy_response, mark_sensitive_admin_response_no_store,
};
pub(crate) use aether_gateway_handler_support::api_keys::{
    api_key_placeholder_display, generate_gateway_api_key_plaintext,
    generate_gateway_secret_plaintext, masked_gateway_api_key_display, masked_secret_display,
    normalize_optional_api_key_concurrent_limit,
};
pub(crate) use aether_gateway_handler_support::catalog::{
    decrypt_catalog_secret_with_fallbacks, default_provider_key_status_snapshot,
    provider_catalog_key_supports_format, provider_key_health_summary,
    provider_key_status_snapshot_payload, sync_provider_key_oauth_status_snapshot,
    sync_provider_key_quota_status_snapshot,
};
pub(crate) use aether_gateway_handler_support::email_templates::escape_admin_email_template_html;
pub(crate) use aether_gateway_handler_support::internal_metadata::{
    should_expose_internal_metadata, strip_internal_metadata_headers,
};
pub(crate) use aether_gateway_handler_support::management_tokens::build_management_token_payload;
pub(crate) use aether_gateway_handler_support::multipart::{
    find_multipart_boundary, find_multipart_boundary_after_crlf, parse_multipart_boundary,
    parse_multipart_fields, MultipartField, MAX_MULTIPART_PARTS, MAX_MULTIPART_PART_HEADER_BYTES,
};
pub(crate) use aether_gateway_handler_support::normalize::{
    deserialize_optional_json_patch, deserialize_optional_string_list_patch,
    ip_rule_pattern_matches, ip_rules_allow, json_ip_rules_allow, normalize_feature_settings,
    normalize_ip_rules, normalize_json_array, normalize_json_object, normalize_string_list,
    normalize_user_self_feature_settings_update, parse_json_ip_rules,
};
pub(crate) use aether_gateway_handler_support::payment_currency::{
    effective_payment_exchange_rate, normalize_payment_currency, stripe_amount_to_major,
    stripe_amount_to_minor,
};
#[cfg(test)]
pub(crate) use aether_gateway_handler_support::payment_direct::set_refund_failure_stub_for_tests;
pub(crate) use aether_gateway_handler_support::payment_direct::{
    close_direct_gateway_checkout, create_alipay_direct_checkout, create_stripe_direct_checkout,
    create_wxpay_direct_checkout, find_payment_callback_order, payment_callback_settlement_values,
    public_payment_http_client, verify_alipay_notify_callback, verify_wxpay_notify_callback,
    DirectPaymentCheckoutError, DirectPaymentCheckoutInput,
};
pub(crate) use aether_gateway_handler_support::payment_gateway_config::{
    normalize_payment_callback_base_url, normalize_payment_https_url,
    payment_gateway_allow_user_refund, payment_gateway_channels_json, payment_gateway_config_json,
    payment_gateway_provider_for_payment_method,
};
pub(crate) use aether_gateway_handler_support::request_utils::{
    json_string_list, local_proxy_route_requires_buffered_body,
    mark_external_models_official_providers, query_param_bool, query_param_optional_bool,
    query_param_value, security_log_url_origin,
};
pub(crate) use aether_gateway_handler_support::stateless_policy::{
    BACKGROUND_TRUE_NOT_SUPPORTED_DETAIL, CONVERSATION_NOT_SUPPORTED_DETAIL,
    STORE_TRUE_NOT_SUPPORTED_DETAIL,
};

// ---------------------------------------------------------------------------
// `aether-system-config` re-exports
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) use aether_system_config::decrypt_system_config_secret;
pub(crate) use aether_system_config::{
    bark_device_key_binding, encrypt_ldap_bind_password, encrypt_system_config_secret,
    ldap_attribute_description_is_valid, ldap_bind_password_binding_matches,
    ldap_distinguished_name_is_valid, ldap_module_config_is_valid, ldap_search_filter_is_valid,
    module_available_from_env, normalize_ldap_transport_server_url, smtp_password_binding,
    stored_secret_uses_known_envelope_family, system_config_bool, system_config_string,
};
pub(crate) use aether_system_config::{
    canonicalize_provider_ops_base_url, open_provider_ops_credential,
    provider_ops_credential_binding_from_config, provider_ops_credential_field_is_secret,
    resolve_provider_ops_same_origin_url, seal_provider_ops_credential,
    ProviderOpsCredentialBinding, PROVIDER_OPS_PERSISTENT_SECRET_FIELDS,
    PROVIDER_OPS_TRANSIENT_METADATA_FIELDS, PROVIDER_OPS_TRANSIENT_SECRET_FIELDS,
};
pub(crate) use aether_system_config::{
    identity_oauth_provider_secret_binding_matches, seal_identity_oauth_provider_client_secret,
};
pub(crate) use aether_system_config::{
    normalize_stripe_client_secret, open_payment_order_stripe_client_secret,
    seal_payment_order_stripe_client_secret, PaymentOrderStripeSecretBinding,
    STRIPE_CLIENT_SECRET_ENCRYPTED_KEY,
};
pub(crate) use aether_system_config::{open_auth_api_key_secret, seal_auth_api_key_secret};
pub(crate) use aether_system_config::{open_payment_gateway_secret, PaymentGatewaySecretBinding};
pub(crate) use aether_system_config::{
    open_provider_catalog_credential, seal_provider_catalog_credential,
    ProviderCatalogCredentialField, ProviderCatalogCredentialProjection,
};
pub(crate) use aether_system_config::{
    open_runtime_secret_payload, open_runtime_secret_payload_with_encryption_key,
    runtime_secret_payload_is_sealed, runtime_secret_uses_previous_key,
    seal_runtime_secret_payload, seal_runtime_secret_payload_with_encryption_key,
};

// ---------------------------------------------------------------------------
// The host adapters
// ---------------------------------------------------------------------------
//
// `aether-system-config` owns the config reads and the stored-secret envelope
// stack, and it cannot name `AppState` — the app depends on the crate. This is
// the single place the gateway answers its ports, so the crate's view of the host
// is exactly the six traits below and nothing else.
//
// Every method delegates straight through. The only work done here is the error
// narrowing: `GatewayError` carries richer variants than the cross-crate contract,
// and `into_contract_error` keeps the operator-facing message for the `Internal`
// case (a `to_string()` round trip would flatten it to "internal error").
//
// The six `decrypt_or_migrate_*` functions below are wrappers rather than
// re-exports. Their app-side call sites (secret rotation, system export, LDAP
// login, admin SMTP probing, the OAuth gateway port) still match on
// `GatewayError`, so the app-facing shape has to stay `GatewayError`; the
// conversion is `From<ContractError> for GatewayError`, which preserves the
// message. Everything that only *returns* data is a plain re-export above.

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::{
    CompareAndSwapAuthApiKeyCiphertext, StoredAuthApiKeyExportRecord,
};
use aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig;
use aether_data_contracts::repository::billing::PaymentGatewayConfigRecord;
use aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use aether_data_contracts::repository::wallet::StoredAdminPaymentOrder;
use aether_gateway_handler_support::ports::PaymentDirectHost;
use aether_system_config::{
    ApiKeySecretStore, BarkDeviceKeyBinding, LdapBindPasswordStore, OAuthProviderSecretStore,
    SecretKeyRing, SecretOpener, SmtpPasswordBinding, SystemConfigSource,
};
use serde_json::Value;

use crate::{AppState, GatewayError};

impl SystemConfigSource for AppState {
    fn read_system_config_value(
        &self,
        key: &str,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send {
        async move {
            AppState::read_system_config_json_value(self, key)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn read_system_config_value_strong(
        &self,
        key: &str,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send {
        async move {
            AppState::read_system_config_json_value_strong(self, key)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn compare_and_set_system_config_string_value(
        &self,
        key: &str,
        expected: &str,
        replacement: &str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send {
        async move {
            // Inherent associated functions take precedence over this trait's, so
            // the path below reaches `AppState`'s own method and not itself.
            AppState::compare_and_set_system_config_string_value(self, key, expected, replacement)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }
}

impl SecretKeyRing for AppState {
    fn encryption_key(&self) -> Option<&str> {
        // Inherent method again: the same name, deliberately, so the port reads
        // like the accessor it exposes.
        AppState::encryption_key(self)
    }

    fn previous_encryption_key(&self) -> Option<&str> {
        AppState::previous_encryption_key(self)
    }
}

impl LdapBindPasswordStore for AppState {
    fn get_ldap_module_config(
        &self,
    ) -> impl Future<Output = Result<Option<StoredLdapModuleConfig>, ContractError>> + Send {
        async move {
            AppState::get_ldap_module_config(self)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn compare_and_swap_ldap_bind_password(
        &self,
        expected: &str,
        replacement: &str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send {
        async move {
            AppState::compare_and_swap_ldap_bind_password(self, expected, replacement)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }
}

impl OAuthProviderSecretStore for AppState {
    fn get_oauth_provider_config(
        &self,
        provider_type: &str,
    ) -> impl Future<Output = Result<Option<StoredOAuthProviderConfig>, ContractError>> + Send {
        async move {
            AppState::get_oauth_provider_config(self, provider_type)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn compare_and_swap_oauth_provider_client_secret(
        &self,
        provider_type: &str,
        expected: &str,
        replacement: &str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send {
        async move {
            AppState::compare_and_swap_oauth_provider_client_secret(
                self,
                provider_type,
                expected,
                replacement,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }
}

impl ApiKeySecretStore for AppState {
    fn compare_and_swap_api_key_ciphertext(
        &self,
        mutation: &CompareAndSwapAuthApiKeyCiphertext,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send {
        async move {
            AppState::compare_and_swap_api_key_ciphertext(self, mutation)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn list_auth_api_key_export_records_by_ids(
        &self,
        api_key_ids: &[String],
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, ContractError>> + Send {
        async move {
            AppState::list_auth_api_key_export_records_by_ids(self, api_key_ids)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }
}

/// The notification port: read one config value, open three stored secrets.
///
/// `aether-notification` is the caller. It gets these four questions answered and
/// nothing else about the host.
impl SecretOpener for AppState {
    fn open_smtp_password(
        &self,
        binding: &SmtpPasswordBinding,
        stored: String,
    ) -> impl Future<Output = Result<String, ContractError>> + Send {
        async move {
            aether_system_config::decrypt_or_migrate_smtp_password(self, binding, stored).await
        }
    }

    fn open_bark_device_key(
        &self,
        binding: &BarkDeviceKeyBinding,
        stored: String,
    ) -> impl Future<Output = Result<String, ContractError>> + Send {
        async move {
            aether_system_config::decrypt_or_migrate_bark_device_key(self, binding, stored).await
        }
    }

    fn open_system_config_secret(
        &self,
        key: &str,
        stored: String,
    ) -> impl Future<Output = Result<String, ContractError>> + Send {
        async move {
            aether_system_config::decrypt_or_migrate_system_config_secret(self, key, stored).await
        }
    }
}

/// The direct payment gateways' host port: two reads, plus the key ring above.
///
/// Both reads map `GatewayError` down to `ContractError` with
/// `into_contract_error`, which keeps the operator-facing message here — the
/// payment paths discard it on purpose (they answer a callback with a fixed
/// refusal), but a checkout that fails to load its configuration still wants the
/// real reason.
impl PaymentDirectHost for AppState {
    fn find_payment_gateway_config(
        &self,
        provider: &str,
    ) -> impl Future<Output = Result<Option<PaymentGatewayConfigRecord>, ContractError>> + Send
    {
        async move {
            AppState::find_payment_gateway_config(self, provider)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn find_payment_order_by_order_no(
        &self,
        order_no: &str,
    ) -> impl Future<Output = Result<Option<StoredAdminPaymentOrder>, ContractError>> + Send {
        async move {
            AppState::find_payment_order_by_order_no(self, order_no)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }
}

// ---------------------------------------------------------------------------
// `GatewayError`-shaped wrappers over the crate's migration entry points
// ---------------------------------------------------------------------------

pub(crate) async fn decrypt_or_migrate_smtp_password(
    state: &AppState,
    binding: &SmtpPasswordBinding,
    stored: String,
) -> Result<String, GatewayError> {
    aether_system_config::decrypt_or_migrate_smtp_password(state, binding, stored)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_bark_device_key(
    state: &AppState,
    binding: &BarkDeviceKeyBinding,
    stored_value: String,
) -> Result<String, GatewayError> {
    aether_system_config::decrypt_or_migrate_bark_device_key(state, binding, stored_value)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_system_config_secret(
    state: &AppState,
    key: &str,
    stored_value: String,
) -> Result<String, GatewayError> {
    aether_system_config::decrypt_or_migrate_system_config_secret(state, key, stored_value)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_ldap_bind_password(
    state: &AppState,
    config: &StoredLdapModuleConfig,
) -> Result<Option<String>, GatewayError> {
    aether_system_config::decrypt_or_migrate_ldap_bind_password(state, config)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_identity_oauth_provider_client_secret(
    state: &AppState,
    provider: &StoredOAuthProviderConfig,
) -> Result<Option<String>, GatewayError> {
    aether_system_config::decrypt_or_migrate_identity_oauth_provider_client_secret(state, provider)
        .await
        .map_err(GatewayError::from)
}

pub(crate) async fn decrypt_or_migrate_auth_api_key_secret(
    state: &AppState,
    initial: &StoredAuthApiKeyExportRecord,
) -> Result<String, GatewayError> {
    aether_system_config::decrypt_or_migrate_auth_api_key_secret(state, initial)
        .await
        .map_err(GatewayError::from)
}

// ---------------------------------------------------------------------------
// Host-shaped wrappers over the helper crate's entry points
// ---------------------------------------------------------------------------
//
// Each wrapper below is the app's answer to something the crate cannot supply,
// kept as a wrapper rather than a change at the call sites:
//
// - `parse_catalog_auth_config_json`, `masked_catalog_api_key_for_provider` and
//   the two email-template readers take a narrow port in the crate; here they take
//   `&AppState`, which is the shape every call site already passes.
// - `read_admin_email_template_payload` and `render_admin_email_template_html`
//   also keep `GatewayError`: the admin templates endpoint forwards the reader's
//   `Result` as its own tail expression, so an unchanged signature is what keeps
//   that endpoint from needing a conversion of its own.
// - `build_admin_provider_key_response` needs the model-fetch error sanitizer,
//   which belongs to the subsystem that produces those errors.
// - `encrypt_catalog_secret_with_fallbacks` is a three-line forward onto the
//   envelope stack, kept test-only.
// - `attach_admin_audit_response` needs the audit writer.

/// The two email-template readers return the app's error type.
///
/// The crate returns `ContractError`; the admin templates endpoint forwards the
/// reader's `Result` as its own tail expression, so an unchanged signature here is
/// what keeps that endpoint from needing a conversion of its own.
pub(crate) async fn read_admin_email_template_payload(
    state: &AppState,
    template_type: &str,
) -> Result<Option<Value>, GatewayError> {
    aether_gateway_handler_support::email_templates::read_admin_email_template_payload(
        state,
        template_type,
    )
    .await
    .map_err(GatewayError::from)
}

pub(crate) fn render_admin_email_template_html(
    template_html: &str,
    variables: &std::collections::BTreeMap<String, String>,
) -> Result<String, GatewayError> {
    aether_gateway_handler_support::email_templates::render_admin_email_template_html(
        template_html,
        variables,
    )
    .map_err(GatewayError::from)
}

pub(crate) fn parse_catalog_auth_config_json(
    state: &AppState,
    key: &StoredProviderCatalogKey,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    aether_gateway_handler_support::catalog::parse_catalog_auth_config_json(state, key)
}

pub(crate) fn masked_catalog_api_key_for_provider(
    state: &AppState,
    key: &StoredProviderCatalogKey,
    provider_type: &str,
) -> String {
    aether_gateway_handler_support::catalog::masked_catalog_api_key_for_provider(
        state,
        key,
        provider_type,
    )
}

pub(crate) fn build_admin_provider_key_response(
    state: &AppState,
    key: &StoredProviderCatalogKey,
    provider_type: &str,
    api_formats: &[String],
    now_unix_secs: u64,
) -> serde_json::Value {
    aether_gateway_handler_support::catalog::build_admin_provider_key_response(
        state,
        crate::model_fetch::safe_model_fetch_error,
        key,
        provider_type,
        api_formats,
        now_unix_secs,
    )
}

#[cfg(test)]
pub(crate) fn encrypt_catalog_secret_with_fallbacks(
    state: &AppState,
    plaintext: &str,
) -> Option<String> {
    aether_system_config::encrypt_catalog_secret_with_configured_key_fallbacks(
        state.encryption_key(),
        plaintext,
    )
}

pub(crate) fn attach_admin_audit_response(
    mut response: axum::response::Response<axum::body::Body>,
    event_name: &'static str,
    action: &'static str,
    target_type: &'static str,
    target_id: &str,
) -> axum::response::Response<axum::body::Body> {
    crate::audit::attach_admin_audit_event(
        &mut response,
        event_name,
        action,
        target_type,
        target_id,
    );
    response
}

#[cfg(test)]
mod host_adapter_tests {
    use crate::data::GatewayDataState;
    use crate::AppState;
    use serde_json::json;
    use std::sync::Arc;

    const TEST_KEY: &str = "smtp_password";

    /// The compare-and-set path has to invalidate the gateway's config cache:
    /// a migration that writes and then reads must not observe the value it just
    /// replaced. The rest of the envelope stack moved to `aether-system-config`
    /// with its own in-memory host; this is the one behaviour that belongs to
    /// `AppState` itself.
    #[tokio::test]
    async fn failed_compare_and_set_invalidates_cached_system_config_value() {
        let data = Arc::new(
            GatewayDataState::disabled()
                .with_encryption_key_for_tests(crate::tests::DEV_FERNET_KEY)
                .with_system_config_values_for_tests([(
                    TEST_KEY.to_string(),
                    json!("value-cached-on-this-node"),
                )]),
        );
        let mut state = AppState::new().expect("gateway state should build");
        state.replace_data_state(Arc::clone(&data));
        assert_eq!(
            state
                .read_system_config_json_value(TEST_KEY)
                .await
                .expect("initial config should cache"),
            Some(json!("value-cached-on-this-node"))
        );

        data.upsert_system_config_value(TEST_KEY, &json!("value-rotated-by-another-node"), None)
            .await
            .expect("simulated remote rotation should persist");
        assert!(!state
            .compare_and_set_system_config_string_value(
                TEST_KEY,
                "value-cached-on-this-node",
                "stale-migration-replacement",
            )
            .await
            .expect("stale compare-and-set should complete"));

        assert_eq!(
            state
                .read_system_config_json_value(TEST_KEY)
                .await
                .expect("config should reload after failed compare-and-set"),
            Some(json!("value-rotated-by-another-node"))
        );
    }
}
