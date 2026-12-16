use std::sync::RwLock;

use async_trait::async_trait;

use aether_data_contracts::repository::auth_modules::{
    AuthModuleReadRepository, StoredOAuthProviderModuleConfig,
};
use aether_data_contracts::DataLayerError;

#[derive(Debug, Default)]
pub struct InMemoryAuthModuleReadRepository {
    oauth_providers: RwLock<Vec<StoredOAuthProviderModuleConfig>>,
}

impl InMemoryAuthModuleReadRepository {
    pub fn seed<I>(oauth_providers: I) -> Self
    where
        I: IntoIterator<Item = StoredOAuthProviderModuleConfig>,
    {
        Self {
            oauth_providers: RwLock::new(oauth_providers.into_iter().collect()),
        }
    }
}

#[async_trait]
impl AuthModuleReadRepository for InMemoryAuthModuleReadRepository {
    async fn list_enabled_oauth_providers(
        &self,
    ) -> Result<Vec<StoredOAuthProviderModuleConfig>, DataLayerError> {
        Ok(self
            .oauth_providers
            .read()
            .expect("auth module oauth provider repository lock")
            .clone())
    }
}
