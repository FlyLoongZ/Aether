//! Canonical system-config keys and key normalization.
//!
//! A key is written by administrators, read by the secret envelope stack and used
//! inside a bound-secret purpose string, and all three must agree on one spelling.
//! So the normalization table lives in the config layer: a renamed legacy key that
//! only one side knows about silently produces a second copy of the value, and for
//! a secret a purpose string that no longer authenticates.
//!
//! The sensitive-key list is here for the same reason: it decides which values are
//! masked on export and never returned in plaintext.

/// The record-level request-log setting that replaced the legacy key.
pub const REQUEST_RECORD_LEVEL_KEY: &str = "request_record_level";

/// The pre-rename request-log key, still accepted on input and deleted
/// alongside [`REQUEST_RECORD_LEVEL_KEY`].
pub const LEGACY_REQUEST_LOG_LEVEL_KEY: &str = "request_log_level";

/// Keys whose value must never be exported or displayed in plaintext.
pub const SENSITIVE_SYSTEM_CONFIG_KEYS: &[&str] = &[
    "smtp_password",
    "turnstile_secret_key",
    "backup_s3_secret_access_key",
    "module.server_chan_push.send_key",
    "module.important_notification.server_chan_send_key",
    "module.bark_push.device_key",
];

/// Map a requested system-config key onto the spelling this deployment stores.
/// Legacy keys are accepted case-insensitively and rewritten. Unknown keys are only
/// trimmed: the config table is administrator-extensible.
pub fn normalize_admin_system_config_key(requested_key: &str) -> String {
    let trimmed = requested_key.trim();
    if trimmed.eq_ignore_ascii_case(LEGACY_REQUEST_LOG_LEVEL_KEY) {
        REQUEST_RECORD_LEVEL_KEY.to_string()
    } else if trimmed.eq_ignore_ascii_case("module.notification_email.enabled") {
        "module.important_notification.enabled".to_string()
    } else if trimmed.eq_ignore_ascii_case("module.important_notification.server_chan_enabled") {
        "module.server_chan_push.enabled".to_string()
    } else if trimmed.eq_ignore_ascii_case("module.important_notification.server_chan_send_key") {
        "module.server_chan_push.send_key".to_string()
    } else if trimmed.eq_ignore_ascii_case("module.important_notification.server_chan_template") {
        "module.server_chan_push.template".to_string()
    } else if let Some(canonical) = SENSITIVE_SYSTEM_CONFIG_KEYS
        .iter()
        .find(|candidate| candidate.eq_ignore_ascii_case(trimmed))
    {
        (*canonical).to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_keys_are_rewritten_to_their_replacement() {
        assert_eq!(
            normalize_admin_system_config_key(" SMTP_PASSWORD "),
            "smtp_password"
        );
        assert_eq!(
            normalize_admin_system_config_key("BACKUP_S3_SECRET_ACCESS_KEY"),
            "backup_s3_secret_access_key"
        );
        assert_eq!(
            normalize_admin_system_config_key("MODULE.BARK_PUSH.DEVICE_KEY"),
            "module.bark_push.device_key"
        );
        assert_eq!(
            normalize_admin_system_config_key("request_log_level"),
            REQUEST_RECORD_LEVEL_KEY
        );
        assert_eq!(
            normalize_admin_system_config_key("module.notification_email.enabled"),
            "module.important_notification.enabled"
        );
        assert_eq!(
            normalize_admin_system_config_key("module.important_notification.server_chan_send_key"),
            "module.server_chan_push.send_key"
        );
        // Unknown keys are trimmed but otherwise left alone.
        assert_eq!(
            normalize_admin_system_config_key("  site_name  "),
            "site_name"
        );
    }
}
