use crate::AppState;

/// Admin-handler methods `Deref` puts within reach of `AdminAppState<'_>`.
impl AppState {
    pub(crate) fn encrypt_system_config_secret(&self, key: &str, secret: &str) -> Option<String> {
        crate::handlers::shared::encrypt_system_config_secret(self, key, secret)
    }

    pub(crate) fn encrypt_ldap_bind_password(
        &self,
        config: &aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig,
        secret: &str,
    ) -> Option<String> {
        crate::handlers::shared::encrypt_ldap_bind_password(self, config, secret)
    }

    pub(crate) fn decrypt_catalog_secret_with_fallbacks(&self, ciphertext: &str) -> Option<String> {
        crate::handlers::admin::shared::decrypt_catalog_secret_with_fallbacks(
            self.encryption_key(),
            ciphertext,
        )
    }

    pub(crate) fn parse_catalog_auth_config_json(
        &self,
        key: &aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey,
    ) -> Option<serde_json::Map<String, serde_json::Value>> {
        crate::handlers::admin::shared::parse_catalog_auth_config_json(self, key)
    }

    pub(crate) fn has_auth_api_key_writer(&self) -> bool {
        self.data.has_auth_api_key_writer()
    }
}
