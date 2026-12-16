use async_trait::async_trait;

fn redacted_optional_secret<T>(value: &Option<T>) -> Option<&'static str> {
    value.as_ref().map(|_| "[REDACTED]")
}

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredOAuthProviderModuleConfig {
    pub provider_type: String,
    pub display_name: String,
    pub client_id: String,
    pub client_secret_encrypted: Option<String>,
    pub redirect_uri: String,
}

impl std::fmt::Debug for StoredOAuthProviderModuleConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredOAuthProviderModuleConfig")
            .field("provider_type", &self.provider_type)
            .field("display_name", &self.display_name)
            .field("client_id", &self.client_id)
            .field(
                "client_secret_encrypted",
                &redacted_optional_secret(&self.client_secret_encrypted),
            )
            .field("redirect_uri", &self.redirect_uri)
            .finish()
    }
}

impl StoredOAuthProviderModuleConfig {
    pub fn new(
        provider_type: String,
        display_name: String,
        client_id: String,
        client_secret_encrypted: Option<String>,
        redirect_uri: String,
    ) -> Result<Self, crate::DataLayerError> {
        if provider_type.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "oauth_providers.provider_type is empty".to_string(),
            ));
        }
        if display_name.trim().is_empty() {
            return Err(crate::DataLayerError::UnexpectedValue(
                "oauth_providers.display_name is empty".to_string(),
            ));
        }
        Ok(Self {
            provider_type,
            display_name,
            client_id,
            client_secret_encrypted,
            redirect_uri,
        })
    }
}

#[async_trait]
pub trait AuthModuleReadRepository: Send + Sync {
    async fn list_enabled_oauth_providers(
        &self,
    ) -> Result<Vec<StoredOAuthProviderModuleConfig>, crate::DataLayerError>;
}

/// Whether an OAuth module counts as configured.
///
/// Both surfaces read the same row: the admin validation counts a module as ready
/// when every provider has a client id, an encrypted secret and a redirect URI, and
/// the public status payload reports the module as active on exactly that condition.
/// A second copy would let the console offer a login the public endpoint calls inactive.
pub fn oauth_module_config_is_valid(providers: &[StoredOAuthProviderModuleConfig]) -> bool {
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

#[cfg(test)]
mod tests {
    use super::StoredOAuthProviderModuleConfig;

    #[test]
    fn auth_module_debug_output_redacts_encrypted_secrets() {
        let oauth_secret = "debug-secret-oauth-ciphertext";
        let oauth = StoredOAuthProviderModuleConfig::new(
            "linuxdo".to_string(),
            "Linux.do".to_string(),
            "client-id".to_string(),
            Some(oauth_secret.to_string()),
            "https://example.com/callback".to_string(),
        )
        .expect("OAuth module config should build");
        let rendered = format!("{oauth:?}");
        assert!(!rendered.contains(oauth_secret));
        assert!(rendered.contains("[REDACTED]"));
    }
}
