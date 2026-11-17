//! Important-notification dispatch — the implementation lives in
//! `aether-notification::dispatch`, and the dispatcher now takes the host
//! directly, so callers pass `&AppState` themselves.
//!
//! What stays here is one test that asserts on the host's envelope stack — an
//! unused channel must not read, let alone migrate, the stored SMTP password.

#[cfg(test)]
pub(crate) use aether_notification::dispatch::{
    IMPORTANT_NOTIFICATION_EMAIL_ENABLED_KEY, IMPORTANT_NOTIFICATION_EMAIL_RECIPIENTS_KEY,
};

#[cfg(test)]
async fn important_notification_configured(
    state: &crate::AppState,
) -> Result<bool, crate::GatewayError> {
    aether_notification::dispatch::important_notification_configured(state)
        .await
        .map_err(crate::GatewayError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
    use serde_json::json;

    use aether_gateway_data::GatewayDataState;

    #[tokio::test]
    async fn unused_email_channel_does_not_load_or_migrate_smtp_password() {
        for (email_enabled, recipients) in [(false, "ops@example.com"), (true, "")] {
            let data = GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY)
                .with_system_config_values_for_tests(vec![
                    (
                        IMPORTANT_NOTIFICATION_EMAIL_ENABLED_KEY.to_string(),
                        json!(email_enabled),
                    ),
                    (
                        IMPORTANT_NOTIFICATION_EMAIL_RECIPIENTS_KEY.to_string(),
                        json!(recipients),
                    ),
                    ("smtp_host".to_string(), json!("smtp.example.com")),
                    ("smtp_user".to_string(), json!("ops@example.com")),
                    ("smtp_password".to_string(), json!("unused-smtp-password")),
                    ("smtp_from_email".to_string(), json!("ops@example.com")),
                ]);
            let state = crate::AppState::new()
                .expect("gateway state should build")
                .with_data_state_for_tests(data);
            assert!(!important_notification_configured(&state).await.unwrap());
            assert_eq!(
                state
                    .read_system_config_json_value_strong("smtp_password")
                    .await
                    .unwrap(),
                Some(json!("unused-smtp-password"))
            );
        }
    }
}
