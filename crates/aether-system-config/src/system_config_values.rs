use std::future::Future;

use aether_contracts::ContractError;
use aether_crypto::{looks_like_python_fernet_ciphertext, SecretContext, SecretKey};

use crate::bindings::{BarkDeviceKeyBinding, SmtpPasswordBinding};
use crate::encryption_key::configured_encryption_key;
use crate::ports::{SecretKeyRing, SystemConfigSource};
use crate::runtime_secret::{
    open_runtime_secret_payload, seal_runtime_secret_payload, warn_secret_open_failure,
};

const SYSTEM_CONFIG_SECRET_MIGRATION_RETRIES: usize = 8;
const BARK_DEVICE_KEY_MIGRATION_RETRIES: usize = 8;
const SYSTEM_CONFIG_SECRET_ENVELOPE_FAMILY_PREFIX: &str = "aether-system-config-secret-";
const SYSTEM_CONFIG_SECRET_BOUND_PURPOSE_VERSION: &str = "system-config-secret-bound-v2";
const SMTP_PASSWORD_BOUND_PURPOSE_V3: &str = "smtp-password-bound-v3";
const BARK_DEVICE_KEY_BOUND_PURPOSE_V2: &str = "bark-device-key-bound-v2";
const BARK_DEVICE_KEY_CONFIG_KEY: &str = "module.bark_push.device_key";
const RUNTIME_SECRET_ENVELOPE_FAMILY_PREFIX: &str = "aether-runtime-secret-";

fn system_config_secret_purpose(key: &str) -> String {
    let key = crate::admin_system_keys::normalize_admin_system_config_key(key);
    format!(
        "{SYSTEM_CONFIG_SECRET_BOUND_PURPOSE_VERSION}\0key-bytes={}\0{key}",
        key.len()
    )
}

// `SmtpPasswordBinding` and `BarkDeviceKeyBinding` live in `crate::bindings`: the
// purpose strings below are computed from exactly the fields canonicalized there,
// which is what makes a binding unforgeable.

fn smtp_password_purpose(binding: &SmtpPasswordBinding) -> String {
    format!(
        "{SMTP_PASSWORD_BOUND_PURPOSE_V3}\0host-bytes={}\0{}\0port={}\0user-bytes={}\0{}\0tls={}\0ssl={}\0field-bytes={}\0smtp_password",
        binding.host.len(),
        binding.host,
        binding.port,
        binding.user.len(),
        binding.user,
        if binding.use_tls { 1 } else { 0 },
        if binding.use_ssl { 1 } else { 0 },
        "smtp_password".len(),
    )
}

pub fn encrypt_smtp_password(
    host: &dyn SecretKeyRing,
    binding: &SmtpPasswordBinding,
    plaintext: &str,
) -> Option<String> {
    if plaintext.contains('\0') {
        return None;
    }
    seal_runtime_secret_payload(host, &smtp_password_purpose(binding), plaintext)
}

fn decrypt_smtp_password_v3(
    host: &dyn SecretKeyRing,
    binding: &SmtpPasswordBinding,
    stored: &str,
) -> Option<String> {
    if !SecretKey::matches_envelope(stored) {
        return None;
    }
    open_runtime_secret_payload(host, &smtp_password_purpose(binding), stored)
        .filter(|plaintext| !plaintext.contains('\0'))
}

pub async fn decrypt_or_migrate_smtp_password<S>(
    host: &S,
    binding: &SmtpPasswordBinding,
    stored: String,
) -> Result<String, ContractError>
where
    S: SystemConfigSource + SecretKeyRing,
{
    let observed = stored.trim();
    let sealed = observed;
    let plaintext = match decrypt_smtp_password_v3(host, binding, observed) {
        // A destination-bound secret under the previous root key must be
        // re-sealed, so it falls through to the migration below.
        Some(plaintext) if !stored_envelope_uses_previous_key(host, sealed) => {
            return Ok(plaintext);
        }
        Some(plaintext) => plaintext,
        None => {
            return Err(system_config_secret_error(
                "stored SMTP password cannot be decrypted",
            ));
        }
    };
    if plaintext.contains('\0') {
        return Err(system_config_secret_error(
            "stored SMTP password contains reserved secret framing",
        ));
    }
    let replacement = encrypt_smtp_password(host, binding, &plaintext)
        .ok_or_else(|| system_config_secret_error("SMTP password migration is unavailable"))?;
    if host
        .compare_and_set_system_config_string_value("smtp_password", stored.trim(), &replacement)
        .await?
    {
        return Ok(plaintext);
    }
    let current = host
        .read_system_config_value_strong("smtp_password")
        .await?
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .ok_or_else(|| system_config_secret_error("stored SMTP password is unavailable"))?;
    decrypt_smtp_password_v3(host, binding, current.trim())
        .ok_or_else(|| system_config_secret_error("stored SMTP password changed during migration"))
}

pub fn encrypt_system_config_secret(
    host: &dyn SecretKeyRing,
    key: &str,
    plaintext: &str,
) -> Option<String> {
    if plaintext.contains('\0') {
        return None;
    }
    let encryption_key = configured_encryption_key(host.encryption_key())?;
    let normalized = crate::admin_system_keys::normalize_admin_system_config_key(key);
    SecretKey::from_secret(encryption_key.as_ref())
        .seal(SecretContext::SystemConfig(&normalized), plaintext)
        .ok()
}

pub fn decrypt_system_config_secret(
    host: &dyn SecretKeyRing,
    key: &str,
    stored: &str,
) -> Option<String> {
    if SecretKey::matches_envelope(stored) {
        let Some(encryption_key) = configured_encryption_key(host.encryption_key()) else {
            warn_secret_open_failure(&system_config_secret_purpose(key), "missing-root-key");
            return None;
        };
        let normalized = crate::admin_system_keys::normalize_admin_system_config_key(key);
        let opened = SecretKey::from_secret(encryption_key.as_ref()).open_with_previous(
            host.previous_encryption_key(),
            SecretContext::SystemConfig(&normalized),
            stored,
        );
        return match opened {
            Ok(plaintext) if !plaintext.contains('\0') => Some(plaintext),
            Ok(_) => {
                warn_secret_open_failure(&system_config_secret_purpose(key), "reserved-framing");
                None
            }
            Err(_) => {
                warn_secret_open_failure(
                    &system_config_secret_purpose(key),
                    "authentication-failed",
                );
                None
            }
        };
    }
    None
}

fn stored_envelope_uses_previous_key(host: &dyn SecretKeyRing, stored: &str) -> bool {
    crate::runtime_secret::runtime_secret_uses_previous_key(host.encryption_key(), stored)
}

pub fn stored_secret_uses_known_envelope_family(value: &str) -> bool {
    SecretKey::matches_envelope(value)
        || value.starts_with(SYSTEM_CONFIG_SECRET_ENVELOPE_FAMILY_PREFIX)
        || value.starts_with(RUNTIME_SECRET_ENVELOPE_FAMILY_PREFIX)
        || value.starts_with("aether-")
}

pub fn module_available_from_env(env_key: &str, default_available: bool) -> bool {
    match std::env::var(env_key) {
        Ok(value) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "yes"
        ),
        Err(_) => default_available,
    }
}

fn bark_device_key_purpose(binding: &BarkDeviceKeyBinding) -> String {
    format!(
        "{BARK_DEVICE_KEY_BOUND_PURPOSE_V2}\0server-url-bytes={}\0{}\0field-bytes={}\0{}",
        binding.server_url.len(),
        binding.server_url,
        BARK_DEVICE_KEY_CONFIG_KEY.len(),
        BARK_DEVICE_KEY_CONFIG_KEY,
    )
}

pub fn encrypt_bark_device_key(
    host: &dyn SecretKeyRing,
    binding: &BarkDeviceKeyBinding,
    plaintext: &str,
) -> Option<String> {
    if plaintext.contains('\0') {
        return None;
    }
    seal_runtime_secret_payload(host, &bark_device_key_purpose(binding), plaintext)
}

fn decrypt_bark_device_key_v2(
    host: &dyn SecretKeyRing,
    binding: &BarkDeviceKeyBinding,
    stored: &str,
) -> Option<String> {
    if !SecretKey::matches_envelope(stored) {
        return None;
    }
    open_runtime_secret_payload(host, &bark_device_key_purpose(binding), stored)
        .filter(|plaintext| !plaintext.contains('\0'))
}

pub async fn decrypt_or_migrate_bark_device_key<S>(
    host: &S,
    binding: &BarkDeviceKeyBinding,
    stored_value: String,
) -> Result<String, ContractError>
where
    S: SystemConfigSource + SecretKeyRing,
{
    let mut observed_raw = stored_value;
    for _ in 0..BARK_DEVICE_KEY_MIGRATION_RETRIES {
        let current_raw =
            read_strong_system_config_secret(host, BARK_DEVICE_KEY_CONFIG_KEY).await?;
        if current_raw != observed_raw {
            observed_raw = current_raw;
            continue;
        }
        let observed = observed_raw.trim();
        // Older Bark entries were written by the generic system-config secret
        // path. They may migrate once, but all new writes are destination-bound.
        let plaintext = if SecretKey::matches_envelope(observed) {
            let branded = decrypt_bark_device_key_v2(host, binding, observed).ok_or_else(|| {
                system_config_secret_error("stored Bark device key cannot be decrypted")
            })?;
            if !stored_envelope_uses_previous_key(host, observed) {
                return Ok(branded);
            }
            // Sealed by the previous root key: re-seal below.
            branded
        } else if let Some(plaintext) =
            decrypt_system_config_secret(host, BARK_DEVICE_KEY_CONFIG_KEY, observed)
        {
            plaintext
        } else {
            if stored_secret_uses_known_envelope_family(observed) {
                return Err(system_config_secret_error(
                    "stored Bark device key cannot be decrypted",
                ));
            }
            if looks_like_python_fernet_ciphertext(observed) {
                return Err(system_config_secret_error(
                    "stored Bark device key uses retired Python-Fernet encryption",
                ));
            }
            observed.to_string()
        };
        if plaintext.contains('\0') {
            return Err(system_config_secret_error(
                "stored Bark device key contains reserved secret framing",
            ));
        }
        let encrypted = encrypt_bark_device_key(host, binding, &plaintext).ok_or_else(|| {
            system_config_secret_error("Bark device key migration is unavailable")
        })?;
        if host
            .compare_and_set_system_config_string_value(
                BARK_DEVICE_KEY_CONFIG_KEY,
                &observed_raw,
                &encrypted,
            )
            .await?
        {
            return Ok(plaintext);
        }
        observed_raw = read_strong_system_config_secret(host, BARK_DEVICE_KEY_CONFIG_KEY).await?;
    }

    Err(system_config_secret_error(
        "Bark device key migration did not stabilize",
    ))
}

pub async fn decrypt_or_migrate_system_config_secret<S>(
    host: &S,
    key: &str,
    stored_value: String,
) -> Result<String, ContractError>
where
    S: SystemConfigSource + SecretKeyRing,
{
    decrypt_or_migrate_system_config_secret_with_before_compare(host, key, stored_value, || async {
    })
    .await
}

async fn decrypt_or_migrate_system_config_secret_with_before_compare<
    S,
    BeforeCompare,
    CompareFuture,
>(
    host: &S,
    key: &str,
    stored_value: String,
    before_compare: BeforeCompare,
) -> Result<String, ContractError>
where
    S: SystemConfigSource + SecretKeyRing,
    BeforeCompare: Fn() -> CompareFuture,
    CompareFuture: Future<Output = ()>,
{
    let mut observed_raw = stored_value;
    for _ in 0..SYSTEM_CONFIG_SECRET_MIGRATION_RETRIES {
        let current_raw = read_strong_system_config_secret(host, key).await?;
        if current_raw != observed_raw {
            observed_raw = current_raw;
            continue;
        }
        let observed = observed_raw.trim();

        let plaintext = if SecretKey::matches_envelope(observed) {
            let plaintext = decrypt_system_config_secret(host, key, observed).ok_or_else(|| {
                system_config_secret_error("stored system configuration secret cannot be decrypted")
            })?;
            if !stored_envelope_uses_previous_key(host, observed) {
                return Ok(plaintext);
            }
            // Sealed by the previous root key: re-seal below.
            plaintext
        } else {
            if stored_secret_uses_known_envelope_family(observed) {
                return Err(system_config_secret_error(
                    "stored system configuration secret cannot be decrypted",
                ));
            }
            if looks_like_python_fernet_ciphertext(observed) {
                return Err(system_config_secret_error(
                    "stored system configuration secret uses retired Python-Fernet encryption",
                ));
            }
            observed.to_string()
        };
        if plaintext.contains('\0') {
            return Err(system_config_secret_error(
                "stored system configuration secret contains reserved secret framing",
            ));
        }
        let encrypted = encrypt_system_config_secret(host, key, &plaintext).ok_or_else(|| {
            system_config_secret_error("system configuration secret migration is unavailable")
        })?;

        before_compare().await;
        if host
            .compare_and_set_system_config_string_value(key, &observed_raw, &encrypted)
            .await?
        {
            return Ok(plaintext);
        }
        observed_raw = read_strong_system_config_secret(host, key).await?;
    }

    Err(system_config_secret_error(
        "system configuration secret migration did not stabilize",
    ))
}

async fn read_strong_system_config_secret<S>(host: &S, key: &str) -> Result<String, ContractError>
where
    S: SystemConfigSource,
{
    host.read_system_config_value_strong(key)
        .await?
        .and_then(|value| {
            value
                .as_str()
                .filter(|value| !value.trim().is_empty())
                .map(ToOwned::to_owned)
        })
        .ok_or_else(|| {
            system_config_secret_error("stored system configuration secret is unavailable")
        })
}

fn system_config_secret_error(message: &str) -> ContractError {
    ContractError::Internal(message.to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        decrypt_bark_device_key_v2, decrypt_or_migrate_bark_device_key,
        decrypt_or_migrate_smtp_password, decrypt_or_migrate_system_config_secret,
        decrypt_or_migrate_system_config_secret_with_before_compare, decrypt_system_config_secret,
        encrypt_bark_device_key, encrypt_smtp_password, encrypt_system_config_secret,
    };
    use crate::bindings::{bark_device_key_binding, smtp_password_binding};
    use crate::ports::SystemConfigSource;
    use crate::test_support::{error_message, TestHost};
    use futures_util::future::join_all;
    use serde_json::json;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use tokio::sync::Barrier;

    const TEST_KEY: &str = "smtp_password";
    const TEST_SECRET: &str = "legacy-plaintext-password";
    const BARK_DEVICE_KEY: &str = "module.bark_push.device_key";

    fn state_with_stored_secret(value: &str) -> TestHost {
        state_with_named_stored_secret(TEST_KEY, value)
    }

    fn state_with_named_stored_secret(key: &str, value: &str) -> TestHost {
        TestHost::credential_fixture().with_config(key, json!(value))
    }

    /// A value the configured rotation is draining: readable, but sealed by the
    /// previous root key, so every reader has to re-seal it.
    const PREVIOUS_ENCRYPTION_KEY: &str = "previous-rotation-key";

    fn seal_with_previous_key(plaintext: &str) -> String {
        encrypt_system_config_secret(
            &TestHost::with_key(PREVIOUS_ENCRYPTION_KEY),
            TEST_KEY,
            plaintext,
        )
        .expect("previous-key fixture should seal")
    }

    fn state_with_previous_key_secret(value: &str) -> TestHost {
        TestHost::credential_fixture()
            .with_previous_key(PREVIOUS_ENCRYPTION_KEY)
            .with_config(TEST_KEY, json!(value))
    }

    async fn stored_config_string(host: &TestHost, key: &str) -> Option<String> {
        host.read_system_config_value_strong(key)
            .await
            .expect("system config should read")
            .and_then(|value| value.as_str().map(ToOwned::to_owned))
    }

    #[tokio::test]
    async fn smtp_password_migrates_a_previous_key_secret_to_the_current_key() {
        let binding = smtp_password_binding(
            "smtp.example.com",
            587,
            Some("ops@example.com"),
            true,
            false,
        )
        .expect("SMTP binding should build");
        let sealed = encrypt_smtp_password(
            &TestHost::with_key(PREVIOUS_ENCRYPTION_KEY),
            &binding,
            TEST_SECRET,
        )
        .expect("previous-key SMTP password should seal");
        let state = state_with_stored_secret(&sealed).with_previous_key(PREVIOUS_ENCRYPTION_KEY);

        let plaintext = decrypt_or_migrate_smtp_password(&state, &binding, sealed.clone())
            .await
            .expect("previous-key SMTP password should migrate");
        assert_eq!(plaintext, TEST_SECRET);
        let migrated = stored_config_string(&state, TEST_KEY)
            .await
            .expect("SMTP password should be a string");
        assert!(migrated.starts_with("aether-secret:v1:"));
        assert_ne!(migrated, sealed);
        assert_eq!(
            decrypt_or_migrate_smtp_password(&state, &binding, migrated.clone())
                .await
                .expect("migrated SMTP password should decrypt"),
            TEST_SECRET
        );
        assert_eq!(
            state
                .read_system_config_value_strong(TEST_KEY)
                .await
                .unwrap(),
            Some(json!(migrated))
        );
    }

    #[tokio::test]
    async fn smtp_password_rejects_invalid_ciphertext_without_rewriting() {
        let binding = smtp_password_binding(
            "smtp.example.com",
            587,
            Some("ops@example.com"),
            true,
            false,
        )
        .expect("SMTP binding should build");
        let fixture_state = state_with_stored_secret(TEST_SECRET);
        let mut tampered = encrypt_system_config_secret(&fixture_state, TEST_KEY, TEST_SECRET)
            .expect("SMTP password should encrypt");
        tampered.replace_range(tampered.len() - 2.., "AA");
        let wrong_key = TestHost::with_key("unavailable-historical-key");
        let invalid_values = [
            tampered,
            encrypt_system_config_secret(&wrong_key, TEST_KEY, TEST_SECRET)
                .expect("wrong-key SMTP password should encrypt"),
            encrypt_system_config_secret(&fixture_state, "other_secret", TEST_SECRET)
                .expect("wrong-purpose secret should encrypt"),
            "aether-system-config-secret-v2:invalid".to_string(),
            "aether-smtp-password-v3:invalid".to_string(),
            "aether-runtime-secret-v1:invalid".to_string(),
            "aether-unknown-secret-v4:invalid".to_string(),
        ];

        for stored in invalid_values {
            let state = state_with_stored_secret(&stored);
            let error = decrypt_or_migrate_smtp_password(&state, &binding, stored.clone())
                .await
                .expect_err("invalid ciphertext must not become an SMTP password");
            assert_eq!(
                error_message(error),
                "stored SMTP password cannot be decrypted"
            );
            assert_eq!(
                state
                    .read_system_config_value_strong(TEST_KEY)
                    .await
                    .unwrap(),
                Some(json!(stored))
            );
        }
    }

    #[tokio::test]
    async fn smtp_password_v3_rejects_changed_transport_binding() {
        let binding = smtp_password_binding(
            "smtp.example.com",
            587,
            Some("ops@example.com"),
            true,
            false,
        )
        .expect("SMTP binding should build");
        let stored = encrypt_smtp_password(
            &state_with_stored_secret(TEST_SECRET),
            &binding,
            TEST_SECRET,
        )
        .expect("SMTP password should encrypt");
        let state = state_with_stored_secret(&stored);
        for changed_binding in [
            smtp_password_binding(
                "other.example.com",
                587,
                Some("ops@example.com"),
                true,
                false,
            ),
            smtp_password_binding(
                "smtp.example.com",
                465,
                Some("ops@example.com"),
                true,
                false,
            ),
            smtp_password_binding(
                "smtp.example.com",
                587,
                Some("other@example.com"),
                true,
                false,
            ),
            smtp_password_binding(
                "smtp.example.com",
                587,
                Some("ops@example.com"),
                false,
                false,
            ),
            smtp_password_binding("smtp.example.com", 587, Some("ops@example.com"), true, true),
        ] {
            assert!(decrypt_or_migrate_smtp_password(
                &state,
                &changed_binding.expect("changed binding should build"),
                stored.clone(),
            )
            .await
            .is_err());
        }
        assert_eq!(
            state
                .read_system_config_value_strong(TEST_KEY)
                .await
                .unwrap(),
            Some(json!(stored))
        );
    }

    #[tokio::test]
    async fn legacy_plaintext_secret_is_lazily_migrated() {
        let state = state_with_stored_secret(TEST_SECRET);

        let plaintext =
            decrypt_or_migrate_system_config_secret(&state, TEST_KEY, TEST_SECRET.to_string())
                .await
                .expect("legacy secret should migrate");
        assert_eq!(plaintext, TEST_SECRET);

        let stored = stored_config_string(&state, TEST_KEY)
            .await
            .expect("stored secret should be a string");
        assert_ne!(stored, TEST_SECRET);
        assert!(stored.starts_with("aether-secret:v1:"));
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored)
                .expect("migrated secret should decrypt"),
            TEST_SECRET
        );
    }

    #[tokio::test]
    async fn legacy_secret_migration_compares_the_untrimmed_stored_value() {
        let stored_raw = format!("  {TEST_SECRET}  ");
        let state = state_with_stored_secret(&stored_raw);

        let plaintext =
            decrypt_or_migrate_system_config_secret(&state, TEST_KEY, TEST_SECRET.to_string())
                .await
                .expect("whitespace-wrapped legacy secret should migrate");
        assert_eq!(plaintext, TEST_SECRET);

        let stored = stored_config_string(&state, TEST_KEY)
            .await
            .expect("stored secret should be a string");
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored).as_deref(),
            Some(TEST_SECRET)
        );
    }

    #[tokio::test]
    async fn concurrent_legacy_reads_do_not_double_encrypt() {
        let state = state_with_stored_secret(TEST_SECRET);
        let reads = (0..16).map(|_| {
            decrypt_or_migrate_system_config_secret(&state, TEST_KEY, TEST_SECRET.to_string())
        });
        for result in join_all(reads).await {
            assert_eq!(
                result.expect("concurrent migration should succeed"),
                TEST_SECRET
            );
        }

        let stored = stored_config_string(&state, TEST_KEY)
            .await
            .expect("stored secret should be a string");
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored)
                .expect("migrated secret should decrypt exactly once"),
            TEST_SECRET
        );
    }

    #[tokio::test]
    async fn stale_cached_ciphertext_does_not_bypass_strong_read() {
        let stale = seal_with_previous_key("credential-before-rotation");
        let current = seal_with_previous_key("credential-after-rotation");
        let state = state_with_previous_key_secret(&current);

        let plaintext = decrypt_or_migrate_system_config_secret(&state, TEST_KEY, stale)
            .await
            .expect("strong read should use the rotated credential");

        assert_eq!(plaintext, "credential-after-rotation");
        let stored = stored_config_string(&state, TEST_KEY)
            .await
            .expect("stored secret should be a string");
        assert_ne!(stored, current);
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored).as_deref(),
            Some("credential-after-rotation")
        );
    }

    #[tokio::test]
    async fn administrator_rotation_wins_race_with_plaintext_migration() {
        let state = state_with_previous_key_secret(TEST_SECRET);
        let rotated_plaintext = "credential-after-administrator-rotation";
        // A value sealed by the previous root key is readable but not migrated,
        // which is exactly the state the concurrent administrator keeps writing.
        let rotated_ciphertext = seal_with_previous_key(rotated_plaintext);
        let reached_compare = Arc::new(Barrier::new(2));
        let resume_compare = Arc::new(Barrier::new(2));
        let first_compare = Arc::new(AtomicBool::new(true));
        let migration_reached_compare = Arc::clone(&reached_compare);
        let migration_resume_compare = Arc::clone(&resume_compare);
        let migration_first_compare = Arc::clone(&first_compare);

        let migration = decrypt_or_migrate_system_config_secret_with_before_compare(
            &state,
            TEST_KEY,
            TEST_SECRET.to_string(),
            move || {
                let reached_compare = Arc::clone(&migration_reached_compare);
                let resume_compare = Arc::clone(&migration_resume_compare);
                let first_compare = Arc::clone(&migration_first_compare);
                async move {
                    if first_compare.swap(false, Ordering::SeqCst) {
                        reached_compare.wait().await;
                        resume_compare.wait().await;
                    }
                }
            },
        );
        let rotation = async {
            reached_compare.wait().await;
            state
                .set_config(TEST_KEY, json!(rotated_ciphertext.clone()))
                .await;
            resume_compare.wait().await;
        };

        let (migration_result, ()) = tokio::join!(migration, rotation);
        assert_eq!(
            migration_result.expect("migration should retry against the rotated value"),
            rotated_plaintext
        );
        let stored = stored_config_string(&state, TEST_KEY)
            .await
            .expect("stored secret should be a string");
        assert_ne!(stored, rotated_ciphertext);
        assert_eq!(
            decrypt_system_config_secret(&state, TEST_KEY, &stored).as_deref(),
            Some(rotated_plaintext)
        );
    }

    #[tokio::test]
    async fn undecryptable_envelope_fails_without_plaintext_fallback() {
        let ciphertext = encrypt_system_config_secret(
            &TestHost::with_key("unavailable-historical-key"),
            TEST_KEY,
            TEST_SECRET,
        )
        .expect("fixture should seal");
        let state = state_with_stored_secret(&ciphertext);

        let error = decrypt_or_migrate_system_config_secret(&state, TEST_KEY, ciphertext.clone())
            .await
            .expect_err("an envelope from an unavailable key must fail closed");
        let error_text = error_message(error);
        assert!(!error_text.contains(TEST_SECRET));
        assert!(!error_text.contains(&ciphertext));
        assert_eq!(
            state
                .read_system_config_value_strong(TEST_KEY)
                .await
                .expect("stored secret should read"),
            Some(json!(ciphertext))
        );
    }

    #[tokio::test]
    async fn system_config_secret_ciphertext_is_bound_to_its_config_key() {
        let sealed = encrypt_system_config_secret(
            &state_with_stored_secret(TEST_SECRET),
            TEST_KEY,
            TEST_SECRET,
        )
        .expect("system config secret should seal");
        let state = state_with_stored_secret(&sealed);

        assert_eq!(
            decrypt_or_migrate_system_config_secret(&state, TEST_KEY, sealed.clone(),)
                .await
                .expect("matching system config secret should open"),
            TEST_SECRET
        );
        let wrong_key = "turnstile_secret_key";
        let wrong_state = state_with_named_stored_secret(wrong_key, &sealed);
        let wrong_key_error =
            decrypt_or_migrate_system_config_secret(&wrong_state, wrong_key, sealed.clone())
                .await
                .expect_err("copied system config secret must fail closed");
        assert!(error_message(wrong_key_error).contains("cannot be decrypted"));
        assert_eq!(
            decrypt_system_config_secret(&state, "SMTP_PASSWORD", &sealed).as_deref(),
            Some(TEST_SECRET)
        );
    }

    #[test]
    fn bark_device_key_ciphertext_is_bound_to_canonical_server_url() {
        let state = state_with_stored_secret(TEST_SECRET);
        let binding = bark_device_key_binding(" HTTPS://Example.COM:443/api/// ")
            .expect("Bark server URL should canonicalize");
        assert_eq!(binding.server_url, "https://example.com/api");
        let equivalent = bark_device_key_binding("https://example.com:443/api")
            .expect("equivalent Bark server URL should canonicalize");
        let sealed = encrypt_bark_device_key(&state, &binding, TEST_SECRET)
            .expect("Bark device key should seal");

        assert_eq!(
            decrypt_bark_device_key_v2(&state, &equivalent, &sealed).as_deref(),
            Some(TEST_SECRET)
        );
        let changed = bark_device_key_binding("https://example.com/other")
            .expect("changed Bark server URL should parse");
        assert!(decrypt_bark_device_key_v2(&state, &changed, &sealed).is_none());
    }

    #[tokio::test]
    async fn legacy_bark_device_key_migrates_to_destination_bound_envelope() {
        let state = state_with_named_stored_secret(BARK_DEVICE_KEY, TEST_SECRET);
        let binding =
            bark_device_key_binding("https://api.day.app").expect("Bark URL should parse");
        let plaintext =
            decrypt_or_migrate_bark_device_key(&state, &binding, TEST_SECRET.to_string())
                .await
                .expect("legacy Bark device key should migrate");
        assert_eq!(plaintext, TEST_SECRET);

        let stored = stored_config_string(&state, BARK_DEVICE_KEY)
            .await
            .expect("Bark device key should remain a string");
        assert!(stored.starts_with("aether-secret:v1:"));
        assert_eq!(
            decrypt_bark_device_key_v2(&state, &binding, &stored).as_deref(),
            Some(TEST_SECRET)
        );
    }

    #[tokio::test]
    async fn bark_device_key_rejects_a_ciphertext_bound_to_another_server_url() {
        let state = state_with_stored_secret(TEST_SECRET);
        let original =
            bark_device_key_binding("https://api.day.app").expect("Bark URL should parse");
        let sealed = encrypt_bark_device_key(&state, &original, TEST_SECRET)
            .expect("Bark device key should seal");
        let state = state_with_named_stored_secret(BARK_DEVICE_KEY, &sealed);
        let changed = bark_device_key_binding("https://bark.example.test/api")
            .expect("changed Bark URL should parse");

        let error = decrypt_or_migrate_bark_device_key(&state, &changed, sealed.clone())
            .await
            .expect_err("Bark device key must not move between destinations");
        assert!(error_message(error).contains("cannot be decrypted"));
        assert_eq!(
            state
                .read_system_config_value_strong(BARK_DEVICE_KEY)
                .await
                .expect("Bark device key should remain readable"),
            Some(json!(sealed))
        );
    }
}
