//! The last `AppState` methods of the provider family: bodies elsewhere, callers that
//! could not move.
//!
//! Every method is a call into a body that now lives in the crate. They exist because app
//! modules outside the provider family name them on a bare `&AppState`;
//! `impl From<ContractError> for GatewayError` is the one error conversion, except for the
//! two record-builder shapes that answer `Result<_, String>` and keep the user-facing
//! `400` detail.
//!
//! `transport.rs` is kept whole because a crate cannot hang an inherent method off
//! `AppState`. The `provider_oauth` key derivations stay for `state/testing.rs`, and the
//! tests at the bottom compare them against the crate's copy.

mod transport;

use aether_admin_api::AdminAppState;

use crate::{AppState, GatewayError, LocalProviderDeleteTaskState};

impl AppState {
    /// The background delete task's entry point; the runner is
    /// `aether_domain_provider::delete_task`'s.
    pub(crate) async fn run_admin_provider_delete_task(
        &self,
        provider_id: &str,
        task_id: &str,
    ) -> Result<LocalProviderDeleteTaskState, GatewayError> {
        crate::handlers::admin::provider::delete_task::run_admin_provider_delete_task(
            &AdminAppState::new(self),
            provider_id,
            task_id,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0).expect("valid test instant")
    }

    use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
    use aether_data_contracts::repository::provider_catalog::{
        ProviderCatalogReadRepository, StoredProviderCatalogKey, StoredProviderCatalogProvider,
    };
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use std::sync::Arc;

    use aether_system_config::{seal_provider_catalog_credential, ProviderCatalogCredentialField};

    fn provider(provider_type: &str) -> StoredProviderCatalogProvider {
        StoredProviderCatalogProvider::new(
            format!("provider-{provider_type}"),
            provider_type.to_string(),
            None,
            provider_type.to_string(),
        )
        .expect("provider should build")
    }

    /// A Codex key the provider has banned is deleted through the credential CAS,
    /// and the sweep counts it. Needs `AppState::new()` plus the testkit's
    /// in-memory catalogue, so it stays on this side of the boundary.
    #[tokio::test]
    async fn cleanup_removes_existing_hard_invalid_codex_key() {
        let provider = provider("codex");
        let credential_state = crate::tests::support::development_credential_fixture_state();
        let key_id = "key-codex-invalid";
        let encrypted_api_key = seal_provider_catalog_credential(
            &credential_state,
            &provider.id,
            key_id,
            ProviderCatalogCredentialField::ApiKey,
            "test-api-key",
        )
        .expect("api key should seal");
        let encrypted_auth_config = seal_provider_catalog_credential(
            &credential_state,
            &provider.id,
            key_id,
            ProviderCatalogCredentialField::AuthConfig,
            r#"{"provider_type":"codex"}"#,
        )
        .expect("auth config should seal");
        let mut key = StoredProviderCatalogKey::new(
            key_id.to_string(),
            provider.id.clone(),
            "Invalid Codex OAuth".to_string(),
            "oauth".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_transport_fields(
            None,
            encrypted_api_key,
            Some(encrypted_auth_config),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("key transport should build");
        key.oauth_invalid_at = Some(ts(1));
        key.oauth_invalid_reason = Some(
            "[OAUTH_EXPIRED] Your authentication token has been invalidated. Please try signing in again."
                .to_string(),
        );
        let repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![provider.clone()],
            vec![],
            vec![key],
        ));
        let state = crate::AppState::new()
            .expect("state should build")
            .with_data_state_for_tests(
                aether_gateway_data::GatewayDataState::with_provider_catalog_repository_for_tests(
                    repository.clone(),
                )
                .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY),
            );

        let affected =
            aether_domain_provider::request::tasks::cleanup_known_banned_provider_catalog_keys(
                &aether_admin_api::AdminAppState::new(&state),
                &provider,
            )
            .await
            .expect("cleanup should succeed");

        assert_eq!(affected, 1);
        assert!(repository
            .list_keys_by_ids(&["key-codex-invalid".to_string()])
            .await
            .expect("keys should read")
            .is_empty());
    }

    /// The three cross-copy crypto checks: seal with this process's `provider_oauth`
    /// derivations, decode with the crate's copy. They need a real `AppState` as the key
    /// ring, and sealing through the app's copy is the only thing that proves the two
    /// copies still agree.
    mod response_decode_tests {
        use aether_domain_provider::request::oauth::{
            admin_provider_oauth_state_secret_purpose, decode_admin_provider_oauth_batch_task,
            decode_admin_provider_oauth_device_session, decode_admin_provider_oauth_state,
        };
        use aether_contracts::ContractError;
        use serde_json::json;

        use crate::provider_oauth::{
            provider_oauth_batch_task_secret_purpose, provider_oauth_device_session_secret_purpose,
            StoredAdminProviderOAuthDeviceSession, StoredAdminProviderOAuthState,
        };

        #[test]
        fn admin_provider_oauth_state_ciphertext_is_bound_to_its_nonce() {
            let app = crate::tests::support::credential_fixture_state();
            let record = StoredAdminProviderOAuthState {
                nonce: "a".repeat(64),
                key_id: "key-1".to_string(),
                provider_id: "provider-1".to_string(),
                provider_type: "codex".to_string(),
                pkce_verifier: Some("verifier".to_string()),
                expected_encrypted_auth_config: None,
                initiated_by_user_id: "admin-1".to_string(),
                initiated_by_session_id: Some("session-1".to_string()),
                initiated_by_management_token_id: None,
                created_at: aether_domain_values::provider::state::current_unix_secs(),
            };
            let plaintext = serde_json::to_string(&record).expect("state should serialize");
            let sealed = crate::handlers::shared::seal_runtime_secret_payload(
                &app,
                &admin_provider_oauth_state_secret_purpose(&record.nonce),
                &plaintext,
            )
            .expect("state should seal");

            assert_eq!(
                decode_admin_provider_oauth_state(&app, &record.nonce, &sealed)
                    .expect("matching state should open")
                    .nonce,
                record.nonce
            );
            assert!(matches!(
                decode_admin_provider_oauth_state(&app, &"b".repeat(64), &sealed),
                Err(ContractError::Client { status: 400, .. })
            ));
            assert!(matches!(
                decode_admin_provider_oauth_state(&app, &record.nonce, "damaged-ciphertext"),
                Err(ContractError::Client { status: 400, .. })
            ));
        }

        #[test]
        fn admin_provider_oauth_device_session_ciphertext_is_bound_to_session_and_principal() {
            let app = crate::tests::support::credential_fixture_state();
            let now = aether_domain_values::provider::state::current_unix_secs();
            let record = StoredAdminProviderOAuthDeviceSession {
                session_id: "session-123".to_string(),
                provider_id: "provider-1".to_string(),
                initiated_by_user_id: "admin-1".to_string(),
                initiated_by_session_id: Some("admin-session-1".to_string()),
                initiated_by_management_token_id: None,
                region: "us-east-1".to_string(),
                client_id: "client-1".to_string(),
                client_secret: "secret-1".to_string(),
                device_code: "device-code-1".to_string(),
                auth_type: Some("idc".to_string()),
                social_provider: None,
                code_verifier: None,
                redirect_uri: None,
                machine_id: None,
                interval: 5,
                expires_at_unix_secs: now.saturating_add(600),
                status: "pending".to_string(),
                proxy_node_id: None,
                created_at: now,
                key_id: None,
                email: None,
                replaced: false,
                error_msg: None,
            };
            let plaintext =
                serde_json::to_string(&record).expect("device session should serialize");
            let sealed = crate::handlers::shared::seal_runtime_secret_payload(
                &app,
                &provider_oauth_device_session_secret_purpose(&record.session_id),
                &plaintext,
            )
            .expect("device session should seal");

            let decoded =
                decode_admin_provider_oauth_device_session(&app, &record.session_id, &sealed)
                    .expect("matching device session should open");
            assert_eq!(decoded.session_id, record.session_id);
            assert_eq!(decoded.initiated_by_user_id, record.initiated_by_user_id);
            assert_eq!(
                decoded.initiated_by_session_id,
                record.initiated_by_session_id
            );
            assert!(matches!(
                decode_admin_provider_oauth_device_session(&app, "session-456", &sealed),
                Err(ContractError::Client { status: 400, .. })
            ));
            assert!(matches!(
                decode_admin_provider_oauth_device_session(
                    &app,
                    &record.session_id,
                    "damaged-ciphertext"
                ),
                Err(ContractError::Client { status: 400, .. })
            ));

            let mut mismatched = record.clone();
            mismatched.session_id = "session-456".to_string();
            let mismatched_plaintext =
                serde_json::to_string(&mismatched).expect("mismatched session should serialize");
            let mismatched_sealed = crate::handlers::shared::seal_runtime_secret_payload(
                &app,
                &provider_oauth_device_session_secret_purpose("session-123"),
                &mismatched_plaintext,
            )
            .expect("mismatched session should seal");
            assert!(matches!(
                decode_admin_provider_oauth_device_session(&app, "session-123", &mismatched_sealed),
                Err(ContractError::Client { status: 400, .. })
            ));
        }

        #[test]
        fn admin_provider_oauth_batch_task_ciphertext_is_bound_to_task_id() {
            let app = crate::tests::support::credential_fixture_state();
            let task = json!({
                "task_id": "task-123",
                "provider_id": "provider-1",
                "provider_type": "codex",
                "status": "processing",
            });
            let plaintext = task.to_string();
            let sealed = crate::handlers::shared::seal_runtime_secret_payload(
                &app,
                &provider_oauth_batch_task_secret_purpose("task-123"),
                &plaintext,
            )
            .expect("batch task should seal");

            assert_eq!(
                decode_admin_provider_oauth_batch_task(&app, "task-123", &sealed)
                    .expect("matching batch task should open"),
                task
            );
            assert!(decode_admin_provider_oauth_batch_task(&app, "task-456", &sealed).is_err());

            let mismatched = json!({
                "task_id": "task-456",
                "provider_id": "provider-1",
                "status": "processing",
            });
            let mismatched_sealed = crate::handlers::shared::seal_runtime_secret_payload(
                &app,
                &provider_oauth_batch_task_secret_purpose("task-123"),
                &mismatched.to_string(),
            )
            .expect("mismatched batch task should seal");
            assert!(
                decode_admin_provider_oauth_batch_task(&app, "task-123", &mismatched_sealed)
                    .is_err()
            );
        }
    }
}
