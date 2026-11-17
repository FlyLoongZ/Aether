//! ServerChan push — the implementation now lives in
//! `aether-notification::server_chan`.
//!
//! The only gateway-side consumer is the admin module status page. The
//! SendKey migration test stays here because it asserts on the host's envelope
//! stack (`read_system_config_json_value_strong` + `decrypt_system_config_secret`),
//! which is the gateway's, not the crate's.

#[cfg(test)]
mod tests {
    use crate::AppState;

    use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
    use aether_notification::server_chan::{
        read_server_chan_push_config, LEGACY_SERVER_CHAN_SEND_KEY_KEY,
    };

    use aether_gateway_data::GatewayDataState;
    use std::sync::Arc;

    #[tokio::test]
    async fn legacy_send_key_is_migrated_at_its_original_config_key() {
        let plaintext = "SCT-legacy-plaintext-send-key";
        let data = GatewayDataState::disabled()
            .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY)
            .with_system_config_values_for_tests([(
                LEGACY_SERVER_CHAN_SEND_KEY_KEY.to_string(),
                serde_json::json!(plaintext),
            )]);
        let mut state = AppState::new().expect("gateway state should build");
        state.replace_data_state(Arc::new(data));

        let config = read_server_chan_push_config(&state)
            .await
            .expect("legacy config should read");
        assert_eq!(config.send_key.as_deref(), Some(plaintext));

        let stored = state
            .read_system_config_json_value_strong(LEGACY_SERVER_CHAN_SEND_KEY_KEY)
            .await
            .expect("migrated legacy key should read")
            .and_then(|value| value.as_str().map(ToOwned::to_owned))
            .expect("migrated legacy key should remain a string");
        assert_ne!(stored, plaintext);
        assert_eq!(
            crate::handlers::shared::decrypt_system_config_secret(
                &state,
                LEGACY_SERVER_CHAN_SEND_KEY_KEY,
                &stored
            )
            .expect("migrated legacy key should decrypt"),
            plaintext
        );
    }
}
