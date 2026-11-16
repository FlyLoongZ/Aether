//! System-configuration access and the destination-bound secret envelope stack.
//!
//! Two questions for every stored credential: [`ports::SystemConfigSource`] gives a
//! cached read, a strong read and a compare-and-set, and the envelope stack turns a
//! stored secret back into plaintext.
//!
//! Three invariants hold across every format: a ciphertext is bound to its record,
//! because the purpose string is the associated data and is built from the
//! canonicalized destination fields or the record identity; reading migrates,
//! re-sealing under the current key and format with a compare-and-set so a
//! concurrent administrator save wins; and an unrecognized value is an error, never
//! plaintext. Host capabilities are the narrow ports in [`ports`].

mod admin_system_keys;
mod auth_api_key_secret;
pub mod bindings;
mod identity_oauth_provider_secret;
pub mod ldap_validation;
mod legacy_fernet;
mod payment_gateway_secret;
mod payment_order_stripe_secret;
mod payment_url;
pub mod ports;
mod provider_catalog_credential;
mod provider_ops_architecture;
mod provider_ops_credential;
mod runtime_secret;
mod system_config_values;
#[cfg(any(test, feature = "testkit"))]
pub mod test_support;

pub use admin_system_keys::{
    normalize_admin_system_config_key, LEGACY_REQUEST_LOG_LEVEL_KEY, REQUEST_RECORD_LEVEL_KEY,
    SENSITIVE_SYSTEM_CONFIG_KEYS,
};
pub use bindings::{
    bark_device_key_binding, canonical_bark_server_url, smtp_password_binding,
    BarkDeviceKeyBinding, SmtpPasswordBinding,
};
pub use ldap_validation::{
    ldap_attribute_description_is_valid, ldap_distinguished_name_is_valid,
    ldap_module_config_fields_are_valid, ldap_module_config_is_valid,
    ldap_module_config_is_valid_strict, ldap_search_filter_is_valid,
    normalize_ldap_transport_server_url, normalize_ldap_transport_server_url_for_tests,
    normalize_ldap_transport_server_url_strict,
};
pub use legacy_fernet::{
    decrypt_catalog_secret_with_fallbacks, effective_catalog_encryption_key_from_config,
};
#[cfg(any(test, feature = "testkit"))]
pub use legacy_fernet::{encrypt_catalog_secret_with_configured_key_fallbacks, DEV_FERNET_KEY};
pub use payment_url::normalize_payment_https_url;
pub use ports::{
    ApiKeySecretStore, LdapBindPasswordStore, OAuthProviderSecretStore, SecretKeyRing,
    SecretOpener, SystemConfigSource,
};

pub use auth_api_key_secret::{
    decrypt_or_migrate_auth_api_key_secret, open_auth_api_key_secret, seal_auth_api_key_secret,
    AuthApiKeySecretProjection,
};
pub use identity_oauth_provider_secret::{
    decrypt_or_migrate_identity_oauth_provider_client_secret,
    identity_oauth_provider_secret_binding_matches, seal_identity_oauth_provider_client_secret,
};
pub use payment_gateway_secret::{
    open_payment_gateway_secret, payment_gateway_secret_is_legacy_unbound,
    seal_payment_gateway_secret, PaymentGatewaySecretBinding, PaymentGatewaySecretProjection,
};
pub use payment_order_stripe_secret::{
    normalize_stripe_client_secret, open_payment_order_stripe_client_secret,
    seal_payment_order_stripe_client_secret, PaymentOrderStripeSecretBinding,
    PaymentOrderStripeSecretProjection, STRIPE_CLIENT_SECRET_ENCRYPTED_KEY,
};
pub use provider_catalog_credential::{
    open_provider_catalog_credential, seal_provider_catalog_credential,
    ProviderCatalogCredentialField, ProviderCatalogCredentialProjection,
};
pub use provider_ops_architecture::{
    admin_provider_ops_is_supported_auth_type, normalize_architecture_id,
};
pub use provider_ops_credential::{
    canonicalize_provider_ops_base_url, open_provider_ops_credential,
    provider_ops_credential_binding_from_config, provider_ops_credential_field_is_secret,
    resolve_provider_ops_same_origin_url, seal_provider_ops_credential,
    ProviderOpsCanonicalDestination, ProviderOpsCredentialBinding, ProviderOpsCredentialProjection,
    PROVIDER_OPS_PERSISTENT_SECRET_FIELDS, PROVIDER_OPS_TRANSIENT_METADATA_FIELDS,
    PROVIDER_OPS_TRANSIENT_SECRET_FIELDS,
};
pub use runtime_secret::{
    open_runtime_secret_payload, open_runtime_secret_payload_with_encryption_key,
    open_runtime_secret_payload_with_key_state, runtime_secret_payload_is_sealed,
    runtime_secret_uses_previous_key, seal_runtime_secret_payload,
    seal_runtime_secret_payload_with_encryption_key, OpenedRuntimeSecret,
};
pub use system_config_values::{
    decrypt_or_migrate_bark_device_key, decrypt_or_migrate_ldap_bind_password,
    decrypt_or_migrate_smtp_password, decrypt_or_migrate_system_config_secret,
    decrypt_system_config_secret, encrypt_bark_device_key, encrypt_ldap_bind_password,
    encrypt_smtp_password, encrypt_system_config_secret, ldap_bind_password_binding_matches,
    module_available_from_env, stored_secret_uses_known_envelope_family,
};
// The JSON coercion helpers are contracts, not this crate's rules; they are
// re-exported so a caller reading a config value through this crate finds the
// readers and the coercions in the same place.
pub use aether_contracts::handler_values::{system_config_bool, system_config_string};
