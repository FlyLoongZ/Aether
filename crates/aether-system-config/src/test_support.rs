//! An in-memory host for this crate's own tests and for dependent test suites.
//!
//! The envelope stack talks to its host only through [`crate::ports`], so the
//! fixture is a plain struct with a map per store — no gateway state, no data
//! layer. It is compiled for `cfg(test)` and for the `testkit` feature, because
//! a `#[cfg(test)]` item is invisible to a dependent crate's tests.

use std::collections::BTreeMap;
use std::sync::Mutex;

use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::{
    CompareAndSwapAuthApiKeyCiphertext, StoredAuthApiKeyExportRecord,
};
use aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig;
use aether_data_contracts::repository::oauth_providers::StoredOAuthProviderConfig;
use serde_json::Value;

use crate::bindings::{BarkDeviceKeyBinding, SmtpPasswordBinding};
use crate::legacy_fernet::DEV_FERNET_KEY;
use crate::ports::{
    ApiKeySecretStore, LdapBindPasswordStore, OAuthProviderSecretStore, SecretKeyRing,
    SecretOpener, SystemConfigSource,
};

/// An in-memory implementation of every port this crate declares.
///
/// Every store is independent, so a test can hand the migration path one record
/// without inventing the rest, and the fixture never answers a question the real
/// host would not.
#[derive(Default)]
pub struct TestHost {
    encryption_key: Option<String>,
    previous_encryption_key: Option<String>,
    config: Mutex<BTreeMap<String, Value>>,
    ldap: Mutex<Option<StoredLdapModuleConfig>>,
    oauth: Mutex<BTreeMap<String, StoredOAuthProviderConfig>>,
    api_keys: Mutex<BTreeMap<String, StoredAuthApiKeyExportRecord>>,
}

impl TestHost {
    /// A host with no root key at all: every sealing and opening attempt fails.
    pub fn without_key() -> Self {
        Self::default()
    }

    /// A host whose current root key is `encryption_key`.
    pub fn with_key(encryption_key: &str) -> Self {
        Self {
            encryption_key: Some(encryption_key.to_string()),
            ..Self::default()
        }
    }

    /// The key the gateway's test suite configures on its fixture states.
    pub fn credential_fixture() -> Self {
        Self::with_key(DEV_FERNET_KEY)
    }

    /// Sets the key a rotation is draining.
    pub fn with_previous_key(mut self, previous_encryption_key: &str) -> Self {
        self.previous_encryption_key = Some(previous_encryption_key.to_string());
        self
    }

    /// Seeds one system-config value.
    pub fn with_config(self, key: &str, value: Value) -> Self {
        self.set_config_now(key, value);
        self
    }

    /// Seeds the LDAP singleton.
    pub fn with_ldap_config(self, config: StoredLdapModuleConfig) -> Self {
        *self.ldap.lock().expect("LDAP fixture store should lock") = Some(config);
        self
    }

    /// Seeds one identity-OAuth provider.
    pub fn with_oauth_provider(self, provider: StoredOAuthProviderConfig) -> Self {
        self.oauth
            .lock()
            .expect("OAuth fixture store should lock")
            .insert(provider.provider_type.trim().to_string(), provider);
        self
    }

    /// Seeds one API-key export record.
    pub fn with_api_key_record(self, record: StoredAuthApiKeyExportRecord) -> Self {
        self.api_keys
            .lock()
            .expect("API-key fixture store should lock")
            .insert(record.api_key_id.clone(), record);
        self
    }

    fn set_config_now(&self, key: &str, value: Value) {
        self.config
            .lock()
            .expect("system-config fixture store should lock")
            .insert(key.to_string(), value);
    }

    /// Writes a system-config value the way an administrator's save would.
    pub async fn set_config(&self, key: &str, value: Value) {
        self.set_config_now(key, value);
    }

    /// Reads a system-config value as the fixture stored it.
    pub fn stored_config(&self, key: &str) -> Option<Value> {
        self.config
            .lock()
            .expect("system-config fixture store should lock")
            .get(key)
            .cloned()
    }

    /// Reads the LDAP singleton as the fixture stored it.
    pub fn stored_ldap_config(&self) -> Option<StoredLdapModuleConfig> {
        self.ldap
            .lock()
            .expect("LDAP fixture store should lock")
            .clone()
    }

    /// Reads one identity-OAuth provider as the fixture stored it.
    pub fn stored_oauth_provider(&self, provider_type: &str) -> Option<StoredOAuthProviderConfig> {
        self.oauth
            .lock()
            .expect("OAuth fixture store should lock")
            .get(provider_type)
            .cloned()
    }

    /// Reads one API-key export record as the fixture stored it.
    pub fn stored_api_key_record(&self, api_key_id: &str) -> Option<StoredAuthApiKeyExportRecord> {
        self.api_keys
            .lock()
            .expect("API-key fixture store should lock")
            .get(api_key_id)
            .cloned()
    }

    /// Replaces one provider's ciphertext and display name, the way a concurrent
    /// administrator save would.
    pub async fn update_oauth_provider(
        &self,
        provider_type: &str,
        client_secret_encrypted: Option<String>,
        display_name: Option<String>,
    ) {
        let mut store = self.oauth.lock().expect("OAuth fixture store should lock");
        let provider = store
            .get_mut(provider_type)
            .expect("fixture provider should exist");
        provider.client_secret_encrypted = client_secret_encrypted;
        if let Some(display_name) = display_name {
            provider.display_name = display_name;
        }
    }
}

/// The operator-facing text of a failed contract, for assertions.
///
/// `ContractError::Internal` hides its payload behind `Display`/`public_message`,
/// so tests that assert on the reason have to match the variant.
pub fn error_message(error: ContractError) -> String {
    match error {
        ContractError::Client { message, .. } => message,
        ContractError::Internal(message) => message,
    }
}

impl SecretKeyRing for TestHost {
    fn encryption_key(&self) -> Option<&str> {
        self.encryption_key.as_deref()
    }

    fn previous_encryption_key(&self) -> Option<&str> {
        self.previous_encryption_key.as_deref()
    }
}

impl SystemConfigSource for TestHost {
    fn read_system_config_value(
        &self,
        key: &str,
    ) -> impl std::future::Future<Output = Result<Option<Value>, ContractError>> + Send {
        let value = self.stored_config(key);
        async move { Ok(value) }
    }

    fn read_system_config_value_strong(
        &self,
        key: &str,
    ) -> impl std::future::Future<Output = Result<Option<Value>, ContractError>> + Send {
        let value = self.stored_config(key);
        async move { Ok(value) }
    }

    fn compare_and_set_system_config_string_value(
        &self,
        key: &str,
        expected: &str,
        replacement: &str,
    ) -> impl std::future::Future<Output = Result<bool, ContractError>> + Send {
        let replaced = {
            let mut store = self
                .config
                .lock()
                .expect("system-config fixture store should lock");
            let matches_expected = store
                .get(key)
                .and_then(Value::as_str)
                .is_some_and(|current| current == expected);
            if matches_expected {
                store.insert(key.to_string(), Value::String(replacement.to_string()));
            }
            matches_expected
        };
        async move { Ok(replaced) }
    }
}

impl LdapBindPasswordStore for TestHost {
    fn get_ldap_module_config(
        &self,
    ) -> impl std::future::Future<Output = Result<Option<StoredLdapModuleConfig>, ContractError>> + Send
    {
        let config = self.stored_ldap_config();
        async move { Ok(config) }
    }

    fn compare_and_swap_ldap_bind_password(
        &self,
        expected: &str,
        replacement: &str,
    ) -> impl std::future::Future<Output = Result<bool, ContractError>> + Send {
        let replaced = {
            let mut store = self.ldap.lock().expect("LDAP fixture store should lock");
            let matches_expected = store
                .as_ref()
                .and_then(|config| config.bind_password_encrypted.as_deref())
                .is_some_and(|current| current == expected);
            if matches_expected {
                if let Some(config) = store.as_mut() {
                    config.bind_password_encrypted = Some(replacement.to_string());
                }
            }
            matches_expected
        };
        async move { Ok(replaced) }
    }
}

impl OAuthProviderSecretStore for TestHost {
    fn get_oauth_provider_config(
        &self,
        provider_type: &str,
    ) -> impl std::future::Future<Output = Result<Option<StoredOAuthProviderConfig>, ContractError>> + Send
    {
        let provider = self.stored_oauth_provider(provider_type);
        async move { Ok(provider) }
    }

    fn compare_and_swap_oauth_provider_client_secret(
        &self,
        provider_type: &str,
        expected: &str,
        replacement: &str,
    ) -> impl std::future::Future<Output = Result<bool, ContractError>> + Send {
        let replaced = {
            let mut store = self.oauth.lock().expect("OAuth fixture store should lock");
            let matches_expected = store
                .get(provider_type)
                .and_then(|provider| provider.client_secret_encrypted.as_deref())
                .is_some_and(|current| current == expected);
            if matches_expected {
                if let Some(provider) = store.get_mut(provider_type) {
                    provider.client_secret_encrypted = Some(replacement.to_string());
                }
            }
            matches_expected
        };
        async move { Ok(replaced) }
    }
}

impl ApiKeySecretStore for TestHost {
    fn compare_and_swap_api_key_ciphertext(
        &self,
        mutation: &CompareAndSwapAuthApiKeyCiphertext,
    ) -> impl std::future::Future<Output = Result<bool, ContractError>> + Send {
        let replaced = {
            let mut store = self
                .api_keys
                .lock()
                .expect("API-key fixture store should lock");
            match store.get_mut(&mutation.api_key_id) {
                Some(record)
                    if record.is_standalone == mutation.is_standalone
                        && record.user_id == mutation.user_id
                        && record.key_hash == mutation.key_hash
                        && record.key_encrypted.as_deref()
                            == Some(mutation.expected_key_encrypted.as_str()) =>
                {
                    record.key_encrypted = Some(mutation.key_encrypted.clone());
                    true
                }
                _ => false,
            }
        };
        async move { Ok(replaced) }
    }

    fn list_auth_api_key_export_records_by_ids(
        &self,
        api_key_ids: &[String],
    ) -> impl std::future::Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, ContractError>> + Send
    {
        let records = {
            let store = self
                .api_keys
                .lock()
                .expect("API-key fixture store should lock");
            api_key_ids
                .iter()
                .filter_map(|api_key_id| store.get(api_key_id).cloned())
                .collect()
        };
        async move { Ok(records) }
    }
}

impl SecretOpener for TestHost {
    fn open_smtp_password(
        &self,
        binding: &SmtpPasswordBinding,
        stored: String,
    ) -> impl std::future::Future<Output = Result<String, ContractError>> + Send {
        async move { crate::decrypt_or_migrate_smtp_password(self, binding, stored).await }
    }

    fn open_bark_device_key(
        &self,
        binding: &BarkDeviceKeyBinding,
        stored: String,
    ) -> impl std::future::Future<Output = Result<String, ContractError>> + Send {
        async move { crate::decrypt_or_migrate_bark_device_key(self, binding, stored).await }
    }

    fn open_system_config_secret(
        &self,
        key: &str,
        stored: String,
    ) -> impl std::future::Future<Output = Result<String, ContractError>> + Send {
        async move { crate::decrypt_or_migrate_system_config_secret(self, key, stored).await }
    }
}
