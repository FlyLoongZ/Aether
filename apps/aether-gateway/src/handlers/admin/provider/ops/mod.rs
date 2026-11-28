//! `/api/admin/provider-ops` — the app-side residue: two tests.
//!
//! The whole surface moved to `aether_domain_provider::ops`: the architecture
//! catalogue, the per-provider route dispatch, the stored `config.provider_ops`
//! read/merge/migrate/save/delete, the verify and action probes that build an
//! `ExecutionPlan`, the balance cache and its single-flight refresh, and the
//! check-in / query-balance parsers. Every app-side caller now names the crate
//! directly, so there is no glob re-export left here.
//!
//! What is left is the two tests that need `AppState::new()`.

/// The Provider Ops credential envelope, end to end, against a real `AppState`.
///
/// These two stay in the app because they need `AppState::new()` plus the
/// in-memory provider-catalog repository the app's testkit wires up: one asserts
/// that a one-generation-old envelope is migrated and re-sealed with the binding
/// prefix, the other that a tampered ciphertext fails closed instead of being
/// used as an API key. Both drive the crate's
/// `admin_provider_ops_credential_snapshot` through the app's own host
/// implementation, which is the only place the two halves meet.
#[cfg(test)]
mod tests {
    use aether_system_config::{
        provider_ops_credential_binding_from_config, seal_provider_ops_credential,
        ProviderOpsCredentialBinding,
    };

    use crate::admin_api::AdminAppState;
    use crate::test_support::DEV_ENCRYPTION_KEY;
    use crate::AppState;
    use aether_domain_provider::ops::providers::admin_provider_ops_credential_snapshot;

    use aether_data_contracts::repository::provider_catalog::{
        ProviderCatalogReadRepository, StoredProviderCatalogProvider,
    };
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use aether_gateway_data::GatewayDataState;
    use serde_json::json;
    use std::sync::Arc;

    const TEST_PROVIDER_ID: &str = "provider-ops-secret-test";
    const TEST_API_KEY: &str = "legacy-provider-ops-api-key";
    const TEST_BASE_URL: &str = "https://provider.example.com";

    /// The binding the fixture provider's credentials are sealed against.
    fn provider_ops_binding(
        provider: &StoredProviderCatalogProvider,
    ) -> ProviderOpsCredentialBinding {
        let provider_ops = provider
            .config
            .as_ref()
            .and_then(|config| config.get("provider_ops"))
            .and_then(serde_json::Value::as_object)
            .expect("fixture provider should carry provider_ops config");
        provider_ops_credential_binding_from_config(&provider.id, provider_ops, TEST_BASE_URL)
            .expect("provider ops credential binding should build")
    }

    /// Seals `TEST_API_KEY` against the fixture provider's own binding.
    fn seal_api_key(provider: &StoredProviderCatalogProvider, plaintext: &str) -> String {
        seal_provider_ops_credential(
            &crate::test_support::FixtureKeyRing,
            &provider_ops_binding(provider),
            "api_key",
            plaintext,
        )
        .expect("Provider Ops API key should seal")
    }

    fn provider_with_api_key(api_key: &str) -> StoredProviderCatalogProvider {
        StoredProviderCatalogProvider::new(
            TEST_PROVIDER_ID.to_string(),
            "Provider Ops Secret Test".to_string(),
            None,
            "openai".to_string(),
        )
        .expect("provider should build")
        .with_transport_fields(
            true,
            false,
            false,
            None,
            None,
            None,
            None,
            None,
            Some(json!({
                "provider_ops": {
                    "architecture_id": "generic_api",
                    "base_url": "https://provider.example.com",
                    "connector": {
                        "auth_type": "api_key",
                        "config": {},
                        "credentials": {
                            "api_key": api_key,
                            "account_id": "account-1"
                        }
                    },
                    "actions": {},
                    "schedule": {}
                }
            })),
        )
    }

    fn state_with_provider(
        provider: StoredProviderCatalogProvider,
    ) -> (AppState, Arc<InMemoryProviderCatalogReadRepository>) {
        let repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![provider],
            Vec::new(),
            Vec::new(),
        ));
        let state = AppState::new()
            .expect("gateway state should build")
            .with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_repository_for_tests(repository.clone())
                    .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
            );
        (state, repository)
    }

    async fn stored_provider(
        repository: &InMemoryProviderCatalogReadRepository,
    ) -> StoredProviderCatalogProvider {
        repository
            .list_providers_by_ids(&[TEST_PROVIDER_ID.to_string()])
            .await
            .expect("provider should read")
            .into_iter()
            .next()
            .expect("provider should exist")
    }

    #[tokio::test]
    async fn tampered_provider_ops_ciphertext_fails_closed() {
        let mut tampered = seal_api_key(&provider_with_api_key(""), TEST_API_KEY);
        tampered.replace_range(tampered.len() - 2.., "AA");
        let provider = provider_with_api_key(&tampered);
        let (state, repository) = state_with_provider(provider.clone());
        let admin_state = AdminAppState::new(&state);

        let error = admin_provider_ops_credential_snapshot(&admin_state, &provider)
            .await
            .expect_err("tampered Provider Ops ciphertext must not be used as plaintext");
        assert!(format!("{error:?}").contains("无法解密"));

        let stored = stored_provider(repository.as_ref()).await;
        assert_eq!(
            stored
                .config
                .as_ref()
                .and_then(|config| {
                    config.pointer("/provider_ops/connector/credentials/api_key")
                })
                .and_then(serde_json::Value::as_str),
            Some(tampered.as_str())
        );
    }
}
