//! The gateway's answers to the ports its extracted helper crates declare.
//!
//! `aether-system-config` owns the config reads and the destination-bound secret
//! envelope stack; `aether-gateway-handler-support` owns the handler-facing helpers.
//! Both answer their ports on [`AppState`] here, delegating straight through and
//! narrowing `GatewayError` to `ContractError` at the edge. Everything the rest of the
//! app addresses as `crate::handlers::shared::…` is re-exported below.
//!
//! `provider_pool`, `usage_stats` and `proxy_execution_path` stay because they re-export
//! the admin provider pool modules and `aether-admin-values`, and read the
//! `x-aether-execution-path` vocabulary from `crate::constants`. The admin audit attach
//! and the `GatewayError`-shaped `decrypt_or_migrate_*` wrappers stay for their callers.

pub(crate) mod provider_pool;
mod proxy_execution_path;
mod usage_stats;

pub(crate) use self::proxy_execution_path::resolve_local_proxy_execution_path;

// ---------------------------------------------------------------------------
// `aether-gateway-handler-support` re-exports
// ---------------------------------------------------------------------------

pub(crate) use aether_gateway_handler_support::admin_proxy::{
    build_admin_proxy_auth_required_response, build_admin_route_not_found_response,
    build_unhandled_admin_proxy_response,
};
pub(crate) use aether_gateway_handler_support::catalog::provider_key_health_summary;
pub(crate) use aether_gateway_handler_support::normalize::{ip_rules_allow, json_ip_rules_allow};
#[cfg(test)]
#[cfg(test)]
pub(crate) use aether_gateway_handler_support::payment_direct::set_refund_failure_stub_for_tests;
pub(crate) use aether_gateway_handler_support::request_utils::{
    local_proxy_route_requires_buffered_body, query_param_value, security_log_url_origin,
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
#[cfg(test)]
pub(crate) use aether_system_config::open_auth_api_key_secret;
#[cfg(test)]
pub(crate) use aether_system_config::open_provider_ops_credential;
#[cfg(test)]
pub(crate) use aether_system_config::seal_runtime_secret_payload;
pub(crate) use aether_system_config::stored_secret_uses_known_envelope_family;
// Only the app's integration tests reach the seal/open helpers through this
// facade; production code calls `aether-system-config` (or the host traits)直接。
#[cfg(test)]
pub(crate) use aether_system_config::{
    open_provider_catalog_credential, runtime_secret_payload_is_sealed,
    ProviderCatalogCredentialField,
};
// The seal/encrypt half is only reached from tests that build an import document
// by hand; production seals through the host traits of the family that owns the
// secret.
#[cfg(test)]
pub(crate) use aether_system_config::{
    encrypt_system_config_secret, provider_ops_credential_binding_from_config,
    seal_auth_api_key_secret,
};

// ---------------------------------------------------------------------------
// The host adapters
// ---------------------------------------------------------------------------
//
// `aether-system-config` cannot name `AppState`, so this is the single place the
// gateway answers its ports. The only work done here is the error narrowing:
// `into_contract_error` keeps the operator-facing message for the `Internal` case,
// which a `to_string()` round trip would flatten to "internal error".
//
// The six `decrypt_or_migrate_*` functions are wrappers rather than re-exports:
// their call sites still match on `GatewayError`, and
// `From<ContractError> for GatewayError` preserves the message.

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
/// The payment paths discard the error message on purpose, but a checkout that fails
/// to load its configuration still wants `into_contract_error`'s real reason.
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

#[cfg(test)]
pub(crate) use crate::secrets_gateway::{
    decrypt_or_migrate_identity_oauth_provider_client_secret, decrypt_or_migrate_ldap_bind_password,
};

// ---------------------------------------------------------------------------
// Host-shaped wrappers over the helper crate's entry points
// ---------------------------------------------------------------------------
//
// Each wrapper is the app's answer to something the crate cannot supply.
// `parse_catalog_auth_config_json` and the two email-template readers take
// `&AppState`, where the crate takes a narrow port. The email-template ones also keep
// `GatewayError`, because the admin templates endpoint forwards the reader's `Result`
// as its own tail expression. `build_admin_provider_key_response` needs the
// model-fetch error sanitizer, `attach_admin_audit_response` the audit writer, and
// `encrypt_catalog_secret_with_fallbacks` is a three-line forward onto the envelope
// stack, kept test-only.

pub(crate) fn parse_catalog_auth_config_json(
    state: &AppState,
    key: &StoredProviderCatalogKey,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    aether_gateway_handler_support::catalog::parse_catalog_auth_config_json(state, key)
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

#[cfg(test)]
mod host_adapter_tests {
    use crate::AppState;
    use aether_gateway_data::GatewayDataState;
    use serde_json::json;
    use std::sync::Arc;

    const TEST_KEY: &str = "smtp_password";

    /// The compare-and-set path has to invalidate the gateway's config cache: a migration
    /// that writes and then reads must not observe the value it just replaced. This is the
    /// one behaviour of the envelope stack that belongs to `AppState` itself.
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
