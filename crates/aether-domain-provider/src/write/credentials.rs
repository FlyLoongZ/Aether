//! Seal and open one provider-catalog credential with the process key ring.
//!
//! Four functions rather than four trait methods: each app counterpart is a thin wrapper around
//! `aether-system-config`'s `seal_provider_catalog_credential` and
//! `open_provider_catalog_credential`, bound to `(provider_id, key_id, field)`.
//! `ProviderHost::provider_ops_secret_key_ring` hands out the ring so the envelope arithmetic
//! stays a leaf function with one implementation, and the same ring seals every credential here.
//!
//! `project` mirrors the app's `project_provider_catalog_key_credential`: no stored value is
//! `Ok(None)`, a stored but empty value is `Err` because it is a corrupt row, and otherwise the
//! envelope opens against `(key.provider_id, key.id, field)`. Every caller either discards the
//! `ContractError::Internal` or replaces it with a sentence of its own.

use aether_contracts::ContractError;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use aether_system_config::{
    open_provider_catalog_credential, seal_provider_catalog_credential,
    ProviderCatalogCredentialField, SecretKeyRing,
};

const EMPTY_CREDENTIAL_DETAIL: &str = "stored provider catalog credential is empty";

/// One key's decrypted API key, or `None` when the row carries no ciphertext.
pub(crate) fn open_key_api_key(
    rings: &dyn SecretKeyRing,
    key: &StoredProviderCatalogKey,
) -> Result<Option<String>, ContractError> {
    project(
        rings,
        key,
        ProviderCatalogCredentialField::ApiKey,
        key.encrypted_api_key.as_deref(),
    )
}

/// One key's decrypted `auth_config` JSON text, or `None` when there is none.
pub(crate) fn open_key_auth_config(
    rings: &dyn SecretKeyRing,
    key: &StoredProviderCatalogKey,
) -> Result<Option<String>, ContractError> {
    project(
        rings,
        key,
        ProviderCatalogCredentialField::AuthConfig,
        key.encrypted_auth_config.as_deref(),
    )
}

/// Seal `plaintext` as `key_id`'s API key inside `provider_id`.
pub(crate) fn seal_key_api_key(
    rings: &dyn SecretKeyRing,
    provider_id: &str,
    key_id: &str,
    plaintext: &str,
) -> Result<String, ContractError> {
    seal(
        rings,
        provider_id,
        key_id,
        ProviderCatalogCredentialField::ApiKey,
        plaintext,
    )
}

/// Seal `plaintext` as `key_id`'s `auth_config` inside `provider_id`.
pub(crate) fn seal_key_auth_config(
    rings: &dyn SecretKeyRing,
    provider_id: &str,
    key_id: &str,
    plaintext: &str,
) -> Result<String, ContractError> {
    seal(
        rings,
        provider_id,
        key_id,
        ProviderCatalogCredentialField::AuthConfig,
        plaintext,
    )
}

fn project(
    rings: &dyn SecretKeyRing,
    key: &StoredProviderCatalogKey,
    field: ProviderCatalogCredentialField,
    stored: Option<&str>,
) -> Result<Option<String>, ContractError> {
    let Some(stored) = stored else {
        return Ok(None);
    };
    if stored.is_empty() {
        return Err(ContractError::Internal(EMPTY_CREDENTIAL_DETAIL.to_string()));
    }
    open_provider_catalog_credential(rings, &key.provider_id, &key.id, field, stored)
        .map(|projection| Some(projection.plaintext))
        .map_err(|message| ContractError::Internal(message.to_string()))
}

fn seal(
    rings: &dyn SecretKeyRing,
    provider_id: &str,
    key_id: &str,
    field: ProviderCatalogCredentialField,
    plaintext: &str,
) -> Result<String, ContractError> {
    seal_provider_catalog_credential(rings, provider_id, key_id, field, plaintext)
        .map_err(|message| ContractError::Internal(message.to_string()))
}
