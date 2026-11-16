use super::*;
use crate::AppState;

/// Admin-handler methods `Deref` puts within reach of `AdminAppState<'_>`.
impl AppState {
    pub(crate) async fn set_provider_catalog_key_learned_rpm_limit(
        &self,
        key_id: &str,
        learned_rpm_limit: Option<u32>,
        updated_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<
        Option<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey>,
        GatewayError,
    > {
        use aether_data_contracts::repository::provider_catalog::{
            ProviderCatalogKeyAdaptiveState, ProviderCatalogKeyAdaptiveStateUpdate,
        };

        for _ in 0..4 {
            let Some(current) = self
                .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
                .await?
                .into_iter()
                .next()
            else {
                return Ok(None);
            };
            let expected = ProviderCatalogKeyAdaptiveState::from(&current);
            if expected.learned_rpm_limit == learned_rpm_limit {
                return Ok(Some(current));
            }
            let mut next = expected.clone();
            next.learned_rpm_limit = learned_rpm_limit;
            if self
                .compare_and_update_provider_catalog_key_adaptive_state(
                    &ProviderCatalogKeyAdaptiveStateUpdate {
                        key_id: key_id.to_string(),
                        expected_encrypted_auth_config: None,
                        expected,
                        next,
                        status_snapshot_patch: serde_json::json!({
                            "learning_confidence": 0.0,
                            "enforcement_active": false
                        }),
                        updated_at,
                    },
                )
                .await?
            {
                return Ok(self
                    .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
                    .await?
                    .into_iter()
                    .next());
            }
        }

        Err(GatewayError::Internal(format!(
            "provider key {key_id} adaptive state changed repeatedly while updating"
        )))
    }

    pub(crate) async fn reset_provider_catalog_key_recovery_state_fenced(
        &self,
        key_id: &str,
        expected_encrypted_auth_config: &str,
    ) -> Result<
        Option<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey>,
        GatewayError,
    > {
        self.reset_provider_catalog_key_recovery_state_inner(
            key_id,
            Some(expected_encrypted_auth_config),
        )
        .await
    }

    async fn reset_provider_catalog_key_recovery_state_inner(
        &self,
        key_id: &str,
        expected_auth_config: Option<&str>,
    ) -> Result<
        Option<aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey>,
        GatewayError,
    > {
        use aether_data_contracts::repository::provider_catalog::ProviderCatalogKeyHealthStateUpdate;

        let empty = serde_json::json!({});
        let mut health_reset = false;
        for _ in 0..4 {
            let Some(current) = self
                .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
                .await?
                .into_iter()
                .next()
            else {
                return Ok(None);
            };
            if expected_auth_config
                .is_some_and(|expected| current.encrypted_auth_config.as_deref() != Some(expected))
            {
                return Ok(None);
            }
            if current.health_by_format.as_ref() == Some(&empty)
                && current.circuit_breaker_by_format.as_ref() == Some(&empty)
            {
                health_reset = true;
                break;
            }
            if self
                .compare_and_update_provider_catalog_key_health_state(
                    &ProviderCatalogKeyHealthStateUpdate {
                        key_id: key_id.to_string(),
                        expected_encrypted_auth_config: expected_auth_config.map(ToOwned::to_owned),
                        expected_health_by_format: current.health_by_format,
                        expected_circuit_breaker_by_format: current.circuit_breaker_by_format,
                        health_by_format: Some(empty.clone()),
                        circuit_breaker_by_format: Some(empty.clone()),
                    },
                )
                .await?
            {
                health_reset = true;
                break;
            }
        }
        if !health_reset {
            return Err(GatewayError::Internal(format!(
                "provider key {key_id} health state changed repeatedly while resetting OAuth recovery state"
            )));
        }
        if expected_auth_config.is_none()
            && !self.reset_provider_catalog_key_error_count(key_id).await?
        {
            return Ok(None);
        }

        let current = self
            .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
            .await?
            .into_iter()
            .next();
        if current.as_ref().is_some_and(|key| {
            expected_auth_config
                .is_some_and(|expected| key.encrypted_auth_config.as_deref() != Some(expected))
        }) {
            return Ok(None);
        }
        Ok(current)
    }
}
