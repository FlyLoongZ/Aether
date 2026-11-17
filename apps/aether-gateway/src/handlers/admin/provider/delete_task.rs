//! 后台 provider 删除与它的映射预览：`aether_admin_provider::delete_task` 的垫片。
//!
//! 两个转发器留在这里，是因为 app 侧调用点直接叫它们；那个测试还要 `AppState::new()` 和进程
//! 真实的 key ring 才能造出带真实信封的 key，它断言的 `mapping_preview_masked_catalog_api_key`
//! 正是为此 `pub`。
//!
//! crate 的运行器回来的任务状态就是 [`LocalProviderDeleteTaskState`]——后台运行器自己的类型——
//! 所以 `status` 字符串原样透到轮询路由的审计判定，中间没有可拷的东西。

use crate::admin_api::AdminAppState;
use crate::{GatewayError, LocalProviderDeleteTaskState};

pub(crate) async fn run_admin_provider_delete_task(
    state: &AdminAppState<'_>,
    provider_id: &str,
    task_id: &str,
) -> Result<LocalProviderDeleteTaskState, GatewayError> {
    aether_admin_provider::delete_task::run_admin_provider_delete_task(state, provider_id, task_id)
        .await
        .map_err(GatewayError::from)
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
