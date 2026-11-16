//! The capabilities the envelope stack needs from its host.
//!
//! The crate cannot name `AppState`, so the app implements these traits once. They
//! are narrow and shape-driven: [`SystemConfigSource`] is the config store at the
//! three consistency levels the stack uses (cached read, strong read,
//! compare-and-set); [`SecretKeyRing`] is the root key and its rotation predecessor;
//! [`SecretOpener`] is the notification port with one method per binding shape; and
//! [`LdapBindPasswordStore`], [`OAuthProviderSecretStore`] and [`ApiKeySecretStore`]
//! are the record stores each migration writes through.
//!
//! Every trait is `Send + Sync` because its methods are awaited inside spawned
//! workers, and the returned futures are `Send` for the same reason.

use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::{
    CompareAndSwapAuthApiKeyCiphertext, StoredAuthApiKeyExportRecord,
};
use aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig;
use aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig;
use serde_json::Value;

use crate::bindings::{BarkDeviceKeyBinding, SmtpPasswordBinding};

/// Reads and compare-and-set writes the host's system-config store.
pub trait SystemConfigSource: Send + Sync {
    /// Reads one system-config value with whatever cache windows the host uses.
    /// `Ok(None)` means "not configured"; a malformed row is `Ok(Some(_))` and the
    /// caller's coercion decides. A secret reader must not use this: a cached
    /// ciphertext can be one rotation behind.
    fn read_system_config_value(
        &self,
        key: &str,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send;

    /// Reads one system-config value past the cache.
    /// Migration loops use this so a stale local cache cannot make them compare-and-set
    /// against a value the store no longer holds.
    fn read_system_config_value_strong(
        &self,
        key: &str,
    ) -> impl Future<Output = Result<Option<Value>, ContractError>> + Send;

    /// Replaces a string value only if it still equals `expected`.
    ///
    /// `Ok(false)` is a lost race, not a failure: the caller re-reads and retries.
    fn compare_and_set_system_config_string_value(
        &self,
        key: &str,
        expected: &str,
        replacement: &str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send;
}

/// The configured root key and the key a rotation is draining.
pub trait SecretKeyRing: Send + Sync {
    /// The key new envelopes are sealed with, or `None` when the host configured
    /// none. `None` makes every sealing and opening attempt fail rather than
    /// fall back to a key of the crate's choosing.
    fn encryption_key(&self) -> Option<&str>;

    /// The key previous envelopes may still be sealed with, or `None`.
    fn previous_encryption_key(&self) -> Option<&str>;
}

/// Opens a stored notification secret, migrating it if the host must.
/// `stored` may already be a current envelope, one under the previous root key, or a
/// legacy format the host can upgrade. The result is the plaintext.
pub trait SecretOpener: Send + Sync {
    /// Opens the stored SMTP password bound to `binding`.
    fn open_smtp_password(
        &self,
        binding: &SmtpPasswordBinding,
        stored: String,
    ) -> impl Future<Output = Result<String, ContractError>> + Send;

    /// Opens the stored Bark device key bound to `binding`.
    fn open_bark_device_key(
        &self,
        binding: &BarkDeviceKeyBinding,
        stored: String,
    ) -> impl Future<Output = Result<String, ContractError>> + Send;

    /// Opens the stored secret bound to config key `key`.
    fn open_system_config_secret(
        &self,
        key: &str,
        stored: String,
    ) -> impl Future<Output = Result<String, ContractError>> + Send;
}

/// The LDAP singleton whose bind password the stack owns.
pub trait LdapBindPasswordStore: Send + Sync {
    /// Reads the stored LDAP module configuration.
    fn get_ldap_module_config(
        &self,
    ) -> impl Future<Output = Result<Option<StoredLdapModuleConfig>, ContractError>> + Send;

    /// Replaces the stored bind password only if it still equals `expected`.
    fn compare_and_swap_ldap_bind_password(
        &self,
        expected: &str,
        replacement: &str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send;
}

/// The identity-OAuth provider records whose client secret the stack owns.
pub trait OAuthProviderSecretStore: Send + Sync {
    /// Reads one provider by its storage key (the trimmed provider type).
    fn get_oauth_provider_config(
        &self,
        provider_type: &str,
    ) -> impl Future<Output = Result<Option<StoredOAuthProviderConfig>, ContractError>> + Send;

    /// Replaces one provider's stored client secret only if it still equals
    /// `expected`.
    fn compare_and_swap_oauth_provider_client_secret(
        &self,
        provider_type: &str,
        expected: &str,
        replacement: &str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send;
}

/// The API-key rows whose revealable plaintext the stack owns.
pub trait ApiKeySecretStore: Send + Sync {
    /// Replaces one API key's ciphertext only if it still equals the value
    /// recorded in `mutation`.
    fn compare_and_swap_api_key_ciphertext(
        &self,
        mutation: &CompareAndSwapAuthApiKeyCiphertext,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send;

    /// Reads the export records for `api_key_ids`; the migration filters the
    /// result down to the identity it is migrating.
    fn list_auth_api_key_export_records_by_ids(
        &self,
        api_key_ids: &[String],
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, ContractError>> + Send;
}
