//! `/api/admin/provider-ops` — a shim over `aether_admin_provider::ops`.
//!
//! The whole surface moved in wave 3: the architecture catalogue, the
//! per-provider route dispatch, the stored `config.provider_ops` read/merge/
//! migrate/save/delete, the verify and action probes that build an
//! `ExecutionPlan`, the balance cache and its single-flight refresh, and the
//! check-in / query-balance parsers.
//!
//! What is left here is the glob re-export and the two tests that need
//! `AppState::new()`.
//!
//! The glob keeps the three paths other parts of the binary spell unchanged:
//!
//! * `handlers/admin/mod.rs` — `admin_provider_ops_local_action_response`,
//!   `admin_provider_ops_credential_snapshot`, `store_admin_provider_ops_balance_cache`;
//! * `handlers/admin/system/host.rs` — the credential snapshot, feeding the
//!   system-transfer credential projection;
//! * `maintenance/runtime/{provider_checkin,provider_quota_alert}.rs` — the
//!   action response and the balance cache store, for the two workers.

pub(crate) use aether_admin_provider::ops::*;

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
    use aether_system_config::open_provider_ops_credential;

    use crate::admin_api::AdminAppState;
    use crate::data::GatewayDataState;
    use crate::handlers::admin::provider::ops::providers::admin_provider_ops_credential_snapshot;
    use crate::tests::DEV_FERNET_KEY;
    use crate::AppState;
    use aether_crypto::{encrypt_python_fernet_plaintext, looks_like_python_fernet_ciphertext};
    use aether_data_contracts::repository::provider_catalog::{
        ProviderCatalogReadRepository, StoredProviderCatalogProvider,
    };
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use serde_json::json;
    use std::sync::Arc;

    const TEST_PROVIDER_ID: &str = "provider-ops-secret-test";
    const TEST_API_KEY: &str = "legacy-provider-ops-api-key";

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
                    .with_encryption_key_for_tests(DEV_FERNET_KEY),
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
    async fn legacy_provider_ops_credentials_are_lazily_migrated() {
        // Legacy means "an authenticated ciphertext in an older format", not
        // plaintext: a stored value that is not recognised ciphertext is now
        // rejected instead of being used as the credential.
        let legacy = encrypt_python_fernet_plaintext(DEV_FERNET_KEY, TEST_API_KEY)
            .expect("legacy Provider Ops API key should encrypt");
        let provider = provider_with_api_key(&legacy);
        let (state, repository) = state_with_provider(provider.clone());
        let admin_state = AdminAppState::new(&state);

        let snapshot = admin_provider_ops_credential_snapshot(&admin_state, &provider)
            .await
            .expect("legacy Provider Ops credential should migrate");
        assert_eq!(snapshot.credentials["api_key"], TEST_API_KEY);
        assert_eq!(snapshot.credentials["account_id"], "account-1");

        let stored = stored_provider(repository.as_ref()).await;
        let ciphertext = stored
            .config
            .as_ref()
            .and_then(|config| config.pointer("/provider_ops/connector/credentials/api_key"))
            .and_then(serde_json::Value::as_str)
            .expect("stored API key should exist");
        assert_ne!(ciphertext, TEST_API_KEY);
        // New migrations use a binding-aware runtime-secret envelope. Keep
        // the legacy Fernet assertion below only for the tamper fixture; a
        // migrated value must no longer be treated as an unbound Fernet blob.
        assert!(ciphertext.starts_with("aether-secret:v1:"));
        assert_eq!(
            open_provider_ops_credential(&state, &snapshot.binding, "api_key", ciphertext)
                .expect("migrated Provider Ops API key should decrypt")
                .plaintext,
            TEST_API_KEY
        );
    }

    #[tokio::test]
    async fn tampered_provider_ops_ciphertext_fails_closed() {
        let mut tampered = encrypt_python_fernet_plaintext(DEV_FERNET_KEY, TEST_API_KEY)
            .expect("Provider Ops API key should encrypt");
        tampered.replace_range(tampered.len() - 2.., "AA");
        assert!(looks_like_python_fernet_ciphertext(&tampered));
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
