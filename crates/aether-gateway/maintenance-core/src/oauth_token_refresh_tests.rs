#[cfg(test)]
mod oauth_token_refresh_tests {
    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0).expect("valid test instant")
    }

    use aether_data_contracts::repository::provider_catalog::{
        StoredProviderCatalogKey, StoredProviderCatalogProvider,
    };

    use super::super::{
        agent_identity_needs_task_recovery, auth_config_has_refresh_token,
        is_nonfatal_legacy_catalog_credential_error, oauth_refresh_candidate,
    };
    use aether_contracts::error_redaction::redact_error_debug;
    use aether_contracts::ContractError;

    #[test]
    fn legacy_antigravity_refresh_token_is_refreshable() {
        assert!(auth_config_has_refresh_token(Some(
            r#"{"refreshToken":"legacy-refresh-token"}"#,
        )));
    }

    #[test]
    fn expiring_antigravity_oauth_key_is_refresh_candidate() {
        let provider = StoredProviderCatalogProvider::new(
            "provider-antigravity".to_string(),
            "Antigravity".to_string(),
            None,
            "antigravity".to_string(),
        )
        .expect("provider should build");
        let mut key = StoredProviderCatalogKey::new(
            "key-antigravity".to_string(),
            provider.id.clone(),
            "Antigravity OAuth".to_string(),
            "oauth".to_string(),
            None,
            true,
        )
        .expect("key should build");
        key.encrypted_auth_config = Some("encrypted-auth-config".to_string());
        key.expires_at = Some(ts(120));

        assert!(oauth_refresh_candidate(&provider, &key, 120));
    }

    #[test]
    fn pending_agent_identity_without_task_is_recoverable() {
        let config = serde_json::json!({
            "auth_mode": "agentIdentity",
            "agent_runtime_id": "runtime-1",
            "agent_private_key": "private-key-present",
        });
        assert!(agent_identity_needs_task_recovery(
            Some(&config.to_string()),
            None,
        ));
    }

    #[test]
    fn refresh_failure_marker_forces_agent_task_recovery() {
        assert!(agent_identity_needs_task_recovery(
            Some("{}"),
            Some("[REFRESH_FAILED] temporary"),
        ));
    }

    #[test]
    fn only_stored_catalog_credential_errors_are_non_fatal() {
        assert!(is_nonfatal_legacy_catalog_credential_error(
            &ContractError::Internal(
                "provider catalog credential is not an authenticated ciphertext".to_string(),
            )
        ));
        assert!(is_nonfatal_legacy_catalog_credential_error(
            &ContractError::Internal(
                "provider_api_keys.auth_config has an invalid provider catalog credential envelope"
                    .to_string(),
            )
        ));
        assert!(!is_nonfatal_legacy_catalog_credential_error(
            &ContractError::Internal("postgres error: connection refused".to_string(),)
        ));
        assert!(!is_nonfatal_legacy_catalog_credential_error(
            &ContractError::Internal(
                "provider catalog credential encryption key is not configured".to_string(),
            )
        ));
        for scope in ["provider", "endpoint", "key"] {
            assert!(is_nonfatal_legacy_catalog_credential_error(
                &ContractError::Internal(format!(
                    "stored {scope} proxy credentials cannot be decrypted"
                ))
            ));
        }
        assert!(is_nonfatal_legacy_catalog_credential_error(
            &ContractError::Internal("stored provider catalog credential is empty".to_string())
        ));
        assert!(is_nonfatal_legacy_catalog_credential_error(
            &ContractError::Internal(
                "Aether secret envelope has the wrong record binding".to_string()
            )
        ));
        for field in ["api_formats", "allowed_models"] {
            assert!(is_nonfatal_legacy_catalog_credential_error(
                &ContractError::Internal(format!(
                    "provider_api_keys.{field} contains a malformed value"
                ))
            ));
        }
        assert!(!is_nonfatal_legacy_catalog_credential_error(
            &ContractError::Internal(
                "endpoint proxy credential encryption is unavailable".to_string(),
            )
        ));
    }

    #[test]
    fn oauth_refresh_failure_detail_preserves_context_without_credentials() {
        let error = ContractError::Internal(
            r#"oauth request failed: status=503 token="refresh-secret" retry=2"#.to_string(),
        );

        let detail = redact_error_debug(&error);

        assert!(detail.contains("oauth request failed"));
        assert!(detail.contains("status=503"));
        assert!(detail.contains("[REDACTED]"));
        assert!(!detail.contains("refresh-secret"));
    }
}
