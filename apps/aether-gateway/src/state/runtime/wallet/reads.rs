use crate::{AppState, GatewayError};

impl AppState {
    pub(crate) async fn find_wallet(
        &self,
        lookup: aether_data_contracts::repository::wallet::WalletLookupKey<'_>,
    ) -> Result<Option<aether_data_contracts::repository::wallet::StoredWalletSnapshot>, GatewayError>
    {
        #[cfg(any(test, feature = "testkit"))]
        if let Some(failed_user_id) = self.auth_wallet_lookup_error_for_tests.as_deref() {
            let lookup_user_id = match &lookup {
                aether_data_contracts::repository::wallet::WalletLookupKey::UserId(user_id) => {
                    Some(*user_id)
                }
                _ => None,
            };
            if lookup_user_id == Some(failed_user_id) {
                return Err(GatewayError::Internal(
                    "injected test wallet lookup failure".to_string(),
                ));
            }
        }

        #[cfg(test)]
        if let Some(store) = self.auth_wallet_store.as_ref() {
            let wallet = {
                let wallets = store.lock().expect("auth wallet store should lock");
                match lookup {
                    aether_data_contracts::repository::wallet::WalletLookupKey::WalletId(
                        wallet_id,
                    ) => wallets.get(wallet_id).cloned(),
                    aether_data_contracts::repository::wallet::WalletLookupKey::UserId(user_id) => {
                        wallets
                            .values()
                            .find(|wallet| wallet.user_id.as_deref() == Some(user_id))
                            .cloned()
                    }
                    aether_data_contracts::repository::wallet::WalletLookupKey::ApiKeyId(
                        api_key_id,
                    ) => wallets
                        .values()
                        .find(|wallet| wallet.api_key_id.as_deref() == Some(api_key_id))
                        .cloned(),
                }
            };
            if wallet.is_some() {
                return Ok(wallet);
            }
        }

        self.data
            .find_wallet(lookup)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn read_wallet_snapshot_for_auth(
        &self,
        user_id: &str,
        api_key_id: &str,
        api_key_is_standalone: bool,
    ) -> Result<Option<aether_data_contracts::repository::wallet::StoredWalletSnapshot>, GatewayError>
    {
        let user_id = user_id.trim();
        let api_key_id = api_key_id.trim();
        let lookup = if api_key_is_standalone {
            if api_key_id.is_empty() {
                None
            } else {
                Some((
                    format!("api_key:{api_key_id}"),
                    aether_data_contracts::repository::wallet::WalletLookupKey::ApiKeyId(
                        api_key_id,
                    ),
                ))
            }
        } else if !user_id.is_empty() {
            Some((
                format!("user:{user_id}"),
                aether_data_contracts::repository::wallet::WalletLookupKey::UserId(user_id),
            ))
        } else if !api_key_id.is_empty() {
            Some((
                format!("api_key:{api_key_id}"),
                aether_data_contracts::repository::wallet::WalletLookupKey::ApiKeyId(api_key_id),
            ))
        } else {
            None
        };

        let Some((cache_key, lookup)) = lookup else {
            return Ok(None);
        };

        let ttl = self.frontdoor_runtime_guards.auth_capacity_cache_ttl;
        if ttl.is_zero() {
            return self
                .read_wallet_snapshot_for_auth_uncached(user_id, api_key_id, api_key_is_standalone)
                .await;
        }

        self.auth_wallet_snapshot_cache
            .get_or_load(cache_key, ttl, || async move {
                let _permit = self.acquire_auth_snapshot_load_gate().await?;
                self.find_wallet(lookup).await
            })
            .await
            .map_err(GatewayError::from)
    }

    pub(crate) async fn read_wallet_snapshot_for_auth_uncached(
        &self,
        user_id: &str,
        api_key_id: &str,
        api_key_is_standalone: bool,
    ) -> Result<Option<aether_data_contracts::repository::wallet::StoredWalletSnapshot>, GatewayError>
    {
        let user_id = user_id.trim();
        let api_key_id = api_key_id.trim();
        let lookup = if api_key_is_standalone {
            if api_key_id.is_empty() {
                None
            } else {
                Some(
                    aether_data_contracts::repository::wallet::WalletLookupKey::ApiKeyId(
                        api_key_id,
                    ),
                )
            }
        } else if !user_id.is_empty() {
            Some(aether_data_contracts::repository::wallet::WalletLookupKey::UserId(user_id))
        } else if !api_key_id.is_empty() {
            Some(aether_data_contracts::repository::wallet::WalletLookupKey::ApiKeyId(api_key_id))
        } else {
            None
        };

        let Some(lookup) = lookup else {
            return Ok(None);
        };

        let _permit = self.acquire_auth_snapshot_load_gate().await?;
        self.find_wallet(lookup).await
    }
}
