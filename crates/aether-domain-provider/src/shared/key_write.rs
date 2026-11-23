//! The compare-and-swap envelope for a provider-key update.
//!
//! `build_provider_catalog_key_admin_cas_update` is a pure builder: it takes the key as stored,
//! the key as patched and the provider type, and produces the `ProviderCatalogKeyAdminCasUpdate`
//! the data layer refuses unless the credential it read is still on the row. Three writers need
//! that fence: `write/keys/` where the patch is applied, `oauth/provisioning.rs` and the system
//! importer which re-seal a key themselves, and the pool's banned-key cleanup.
//!
//! The fence is four fields, not one: `encrypted_api_key`, `auth_type`, `provider_id` and
//! `provider_type`, any of which can change independently, plus the Codex credential generation
//! in `upstream_metadata` that a rotation bumps. Fencing on the ciphertext alone would let a
//! rotation be overwritten by a stale patch; fencing on all of them fails closed.

use aether_data_contracts::repository::provider_catalog::{
    ProviderCatalogKeyAdminCasUpdate, ProviderCatalogKeyOAuthCredentialFence,
    StoredProviderCatalogKey,
};
use serde_json::json;

/// Fence a key patch on the credential that was read.
pub fn build_provider_catalog_key_admin_cas_update(
    existing: &StoredProviderCatalogKey,
    updated: StoredProviderCatalogKey,
    provider_type: &str,
) -> ProviderCatalogKeyAdminCasUpdate {
    let previous_generation = existing
        .upstream_metadata
        .as_ref()
        .and_then(|metadata| metadata.pointer("/codex/credential_generation"))
        .and_then(serde_json::Value::as_str);
    let next_generation = updated
        .upstream_metadata
        .as_ref()
        .and_then(|metadata| metadata.pointer("/codex/credential_generation"))
        .and_then(serde_json::Value::as_str);
    let credential_changed = existing.auth_type != updated.auth_type
        || existing.encrypted_api_key != updated.encrypted_api_key
        || existing.encrypted_auth_config != updated.encrypted_auth_config;
    // Only a Codex key carries a credential generation, and only a generation
    // that actually moved is worth writing: re-storing the same value would
    // churn `upstream_metadata` on every unrelated patch.
    let codex_rotation = provider_type
        .trim()
        .eq_ignore_ascii_case("codex")
        .then(|| next_generation.filter(|next| Some(*next) != previous_generation))
        .flatten()
        .map(|generation| {
            json!({
                aether_domain_values::provider::quota::CODEX_CREDENTIAL_GENERATION_KEY: generation,
            })
        });

    ProviderCatalogKeyAdminCasUpdate {
        expected_encrypted_auth_config: existing.encrypted_auth_config.clone(),
        expected_credential: ProviderCatalogKeyOAuthCredentialFence {
            encrypted_api_key: existing.encrypted_api_key.clone(),
            auth_type: existing.auth_type.clone(),
            provider_id: existing.provider_id.clone(),
            provider_type: provider_type.to_string(),
        },
        key: updated,
        codex_rotation,
        reset_oauth_runtime: credential_changed,
    }
}
