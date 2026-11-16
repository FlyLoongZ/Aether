//! The background provider delete and its mapping preview: a shim over
//! `aether_admin_provider::delete_task`.
//!
//! Two forwarders stay here because their app-side callers name them, and the one test
//! needs `AppState::new()` and the process's real key ring to build a key with a genuine
//! envelope. It asserts the crate's `mapping_preview_masked_catalog_api_key`, which is
//! `pub` for that reason.
//!
//! The crate's runner answers its own
//! [`AdminProviderDeleteTask`](aether_admin_provider::host::AdminProviderDeleteTask);
//! `to_local_delete_task` converts it to the app's `LocalProviderDeleteTaskState`, field
//! for field; the `status` string crosses verbatim for the polling route's audit decision.

use crate::admin_api::AdminAppState;
use crate::{GatewayError, LocalProviderDeleteTaskState};

/// Convert the crate's task mirror into the app's task type.
fn to_local_delete_task(
    task: aether_admin_provider::host::AdminProviderDeleteTask,
) -> LocalProviderDeleteTaskState {
    LocalProviderDeleteTaskState {
        task_id: task.task_id,
        provider_id: task.provider_id,
        status: task.status,
        stage: task.stage,
        total_keys: task.total_keys,
        deleted_keys: task.deleted_keys,
        total_endpoints: task.total_endpoints,
        deleted_endpoints: task.deleted_endpoints,
        message: task.message,
    }
}

pub(crate) async fn run_admin_provider_delete_task(
    state: &AdminAppState<'_>,
    provider_id: &str,
    task_id: &str,
) -> Result<LocalProviderDeleteTaskState, GatewayError> {
    let task = aether_admin_provider::delete_task::run_admin_provider_delete_task(
        state,
        provider_id,
        task_id,
    )
    .await?;
    Ok(to_local_delete_task(task))
}

#[cfg(test)]
mod tests {
    use crate::admin_api::AdminAppState;
    use crate::tests::DEV_FERNET_KEY;
    use crate::AppState;
    use aether_admin_provider::delete_task::mapping_preview_masked_catalog_api_key;
    use aether_crypto::encrypt_python_fernet_plaintext;
    use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;

    #[test]
    fn delete_preview_never_masks_internal_agent_identity_placeholder() {
        let app = AppState::new().expect("gateway should build");
        let state = AdminAppState::new(&app);
        let encrypted_placeholder =
            encrypt_python_fernet_plaintext(DEV_FERNET_KEY, "__placeholder__")
                .expect("placeholder should encrypt");
        let encrypted_auth_config = encrypt_python_fernet_plaintext(
            DEV_FERNET_KEY,
            r#"{"auth_mode":"agentIdentity","agent_runtime_id":"runtime-1","agent_private_key":"base64-private-key","task_id":"task-1"}"#,
        )
        .expect("auth config should encrypt");
        let key = StoredProviderCatalogKey::new(
            "key-agent".to_string(),
            "provider-codex".to_string(),
            "agent".to_string(),
            "oauth".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_transport_fields(
            None,
            encrypted_placeholder,
            Some(encrypted_auth_config),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("transport should build");

        assert_eq!(
            mapping_preview_masked_catalog_api_key(&state, &key, "codex"),
            "[Agent Identity]"
        );
    }
}
