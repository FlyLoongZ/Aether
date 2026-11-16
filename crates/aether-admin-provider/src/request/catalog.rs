//! Two key-state writes the admin patch path owns.
//!
//! Both are CAS retry loops over one key row, and both exist because a plain write would race the
//! request path: the adaptive state is maintained by the live scheduler and the health snapshot by
//! the failure path, so an admin write has to say which snapshot it planned against and give up
//! rather than clobber a newer one.
//!
//! The loop stays here rather than on the trait because each iteration is three host capabilities
//! and the decision to retry is a property of the record being defended, not of the process. A row
//! that vanished answers `Ok(None)`; a row that changed under all four attempts answers
//! `ContractError::Internal`, because nothing the client sent caused it.

use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyAdaptiveState, ProviderCatalogKeyAdaptiveStateUpdate,
    ProviderCatalogKeyHealthStateUpdate, StoredProviderCatalogKey,
};
use chrono::{DateTime, Utc};

/// Set one key's `learned_rpm_limit`, preserving the rest of the adaptive state. A no-op when the
/// stored limit already matches, because re-writing it would reset `learning_confidence` and
/// `enforcement_active` for nothing. The host method of the same name forwards here.
pub async fn set_provider_catalog_key_learned_rpm_limit<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    learned_rpm_limit: Option<u32>,
    updated_at: Option<DateTime<Utc>>,
) -> Result<Option<StoredProviderCatalogKey>, ContractError> {
    for _ in 0..4 {
        let Some(current) = state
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
        if state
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
            return Ok(state
                .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
                .await?
                .into_iter()
                .next());
        }
    }

    Err(ContractError::Internal(format!(
        "provider key {key_id} adaptive state changed repeatedly while updating"
    )))
}

/// Clear one key's health and circuit-breaker snapshots, fenced on its credential. The OAuth paths
/// call it after a credential was replaced, so the formats that failed under the old one do not
/// keep the key out of rotation. A refresh that replaced that credential meanwhile abandons the
/// reset.
pub async fn reset_provider_catalog_key_recovery_state_fenced<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    expected_encrypted_auth_config: &str,
) -> Result<Option<StoredProviderCatalogKey>, ContractError> {
    reset_provider_catalog_key_recovery_state_inner(
        state,
        key_id,
        Some(expected_encrypted_auth_config),
    )
    .await
}

/// The unfenced form: `None` skips the credential check and zeroes the counter too.
///
/// Private to this module. A second caller would have to justify skipping both the fence and the
/// error count.
async fn reset_provider_catalog_key_recovery_state_inner<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    expected_auth_config: Option<&str>,
) -> Result<Option<StoredProviderCatalogKey>, ContractError> {
    let empty = serde_json::json!({});
    let mut health_reset = false;
    for _ in 0..4 {
        let Some(current) = state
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
        if state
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
        return Err(ContractError::Internal(format!(
            "provider key {key_id} health state changed repeatedly while resetting OAuth recovery state"
        )));
    }
    if expected_auth_config.is_none()
        && !state.reset_provider_catalog_key_error_count(key_id).await?
    {
        return Ok(None);
    }

    let current = state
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
