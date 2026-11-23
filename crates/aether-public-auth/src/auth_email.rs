//! The email verification challenge and the registration proof.
//!
//! The pending challenge and the "this email is verified" proof both live in
//! runtime-state KV under a key that is an HMAC of the email (plus the
//! verification token, for the proof) under the local-auth secret. The address
//! never appears in a key, so a runtime-state dump cannot become a list of pending
//! sign-ups, and the raw SHA-256 of the address does not yield the key either.
//!
//! The secret comes from [`PublicAuthHost::jwt_secret`], hence the
//! `*_with_secret` twins: handlers call the host-taking functions, the key test
//! drives the twins without a host. `record_auth_email_delivery` is the in-memory
//! sink standing in for SMTP in a test build; it is a behaviour switch, not a log.

use aether_contracts::rfc3339_utc;
use aether_contracts::ContractError;
use aether_gateway_handler_support::email_templates::{
    escape_admin_email_template_html, read_admin_email_template_payload,
    render_admin_email_template_html,
};
use aether_notification::smtp::{
    read_smtp_delivery_config, send_smtp_email, ComposedEmail, SmtpDeliveryConfig,
};
use aether_system_config::system_config_string;
use hmac::{KeyInit, Mac};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::auth_helpers::{
    AUTH_EMAIL_VERIFICATION_PREFIX, AUTH_EMAIL_VERIFIED_PREFIX, AUTH_EMAIL_VERIFIED_TTL_SECS,
};
use crate::host::PublicAuthHost;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
/// One pending email challenge.
/// `pub` because the app keeps the single-consumption test: the concurrency assertion
/// is about `kv_take` and needs a real `AppState`.
pub struct StoredAuthEmailVerificationCode {
    pub(crate) code_hash: String,
    pub(crate) created_at: String,
    pub(crate) verification_token_hash: String,
}

pub(crate) type AuthSmtpConfig = SmtpDeliveryConfig;
pub(crate) type AuthComposedEmail = ComposedEmail;

fn auth_email_storage_key_digest(
    secret: &str,
    domain: &str,
    parts: &[&str],
) -> Result<String, ContractError> {
    let mut mac = hmac::Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| ContractError::Internal("auth email HMAC key invalid".to_string()))?;
    mac.update(b"aether-auth-email-storage-v1\0");
    mac.update(domain.as_bytes());
    for part in parts {
        mac.update(b"\0");
        mac.update(part.as_bytes());
    }
    Ok(mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// The KV key of the pending challenge for `email`.
pub(crate) async fn auth_email_verification_key<H>(
    state: &H,
    email: &str,
) -> Result<String, ContractError>
where
    H: PublicAuthHost,
{
    auth_email_verification_key_with_secret(
        &state
            .jwt_secret()
            .map_err(|detail| ContractError::Internal(detail))?,
        email,
    )
}

fn auth_email_verification_key_with_secret(
    secret: &str,
    email: &str,
) -> Result<String, ContractError> {
    let email = email.trim().to_ascii_lowercase();
    Ok(format!(
        "{AUTH_EMAIL_VERIFICATION_PREFIX}{}",
        auth_email_storage_key_digest(secret, "pending", &[email.as_str()])?
    ))
}

pub(crate) fn generate_auth_verification_code() -> String {
    format!("{:06}", uuid::Uuid::new_v4().as_u128() % 1_000_000)
}

pub(crate) fn generate_auth_verification_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

pub(crate) fn auth_verification_token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.trim().as_bytes()))
}

pub(crate) fn auth_verification_code_hash(verification_token: &str, code: &str) -> String {
    hex::encode(Sha256::digest(
        format!(
            "aether-email-verification\0{}\0{}",
            verification_token.trim(),
            code.trim()
        )
        .as_bytes(),
    ))
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.as_bytes()
        .iter()
        .zip(right.as_bytes())
        .fold(0u8, |difference, (left, right)| difference | (left ^ right))
        == 0
}

/// The KV key of the registration proof for `(email, verification_token)`.
pub(crate) async fn auth_email_registration_proof_key<H>(
    state: &H,
    email: &str,
    verification_token: &str,
) -> Result<String, ContractError>
where
    H: PublicAuthHost,
{
    auth_email_registration_proof_key_with_secret(
        &state
            .jwt_secret()
            .map_err(|detail| ContractError::Internal(detail))?,
        email,
        verification_token,
    )
}

fn auth_email_registration_proof_key_with_secret(
    secret: &str,
    email: &str,
    verification_token: &str,
) -> Result<String, ContractError> {
    let email = email.trim().to_ascii_lowercase();
    Ok(format!(
        "{AUTH_EMAIL_VERIFIED_PREFIX}{}",
        auth_email_storage_key_digest(
            secret,
            "registration-proof",
            &[email.as_str(), verification_token.trim()]
        )?
    ))
}

pub(crate) fn auth_verification_token_matches(
    stored: &StoredAuthEmailVerificationCode,
    verification_token: &str,
) -> bool {
    !verification_token.trim().is_empty()
        && constant_time_eq(
            &stored.verification_token_hash,
            &auth_verification_token_hash(verification_token),
        )
}

pub(crate) fn auth_verification_code_matches(
    stored: &StoredAuthEmailVerificationCode,
    verification_token: &str,
    code: &str,
) -> bool {
    constant_time_eq(
        &stored.code_hash,
        &auth_verification_code_hash(verification_token, code),
    )
}

fn render_auth_template_string(
    template: &str,
    variables: &std::collections::BTreeMap<String, String>,
    escape_html: bool,
) -> Result<String, ContractError> {
    // Bounds come from `aether-domain-values` rather than being restated: the
    // admin template editor validates a subject against the same numbers.
    use aether_domain_values::system::{
        admin_email_template_subject_is_valid, ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_VALUE_BYTES,
        ADMIN_EMAIL_TEMPLATE_MAX_SUBJECT_BYTES,
    };

    if template.len() > ADMIN_EMAIL_TEMPLATE_MAX_SUBJECT_BYTES
        || template.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
    {
        return Err(ContractError::Internal(
            "email template subject is invalid or oversized".to_string(),
        ));
    }
    let mut rendered = template.to_string();
    for (key, value) in variables {
        if value.len() > ADMIN_EMAIL_TEMPLATE_MAX_PREVIEW_VALUE_BYTES {
            return Err(ContractError::Internal(
                "email template variable is oversized".to_string(),
            ));
        }
        let pattern = regex::Regex::new(&format!(r"\{{\{{\s*{}\s*\}}\}}", regex::escape(key)))
            .map_err(|err| ContractError::Internal(err.to_string()))?;
        let replacement = if escape_html {
            escape_admin_email_template_html(value)
        } else {
            value.clone()
        };
        let (matched_bytes, occurrences) = pattern
            .find_iter(&rendered)
            .fold((0usize, 0usize), |(matched, count), found| {
                (matched.saturating_add(found.as_str().len()), count + 1)
            });
        let prospective_len = occurrences
            .checked_mul(replacement.len())
            .and_then(|bytes| {
                rendered
                    .len()
                    .checked_sub(matched_bytes)?
                    .checked_add(bytes)
            });
        if prospective_len.is_none_or(|length| length > ADMIN_EMAIL_TEMPLATE_MAX_SUBJECT_BYTES) {
            return Err(ContractError::Internal(
                "rendered email template subject is oversized".to_string(),
            ));
        }
        rendered = pattern
            .replace_all(&rendered, regex::NoExpand(replacement.as_str()))
            .into_owned();
        if rendered.len() > ADMIN_EMAIL_TEMPLATE_MAX_SUBJECT_BYTES {
            return Err(ContractError::Internal(
                "rendered email template subject is oversized".to_string(),
            ));
        }
    }
    if !admin_email_template_subject_is_valid(&rendered) {
        return Err(ContractError::Internal(
            "rendered email template subject is invalid or oversized".to_string(),
        ));
    }
    Ok(rendered)
}

fn auth_build_verification_text_body(
    app_name: &str,
    email: &str,
    code: &str,
    expire_minutes: i64,
) -> String {
    format!(
        "{app_name}\n\n您的验证码是：{code}\n目标邮箱：{email}\n有效期：{expire_minutes} 分钟\n\n如果这不是您本人的操作，请忽略此邮件。"
    )
}

pub(crate) async fn read_auth_email_verification_code<H>(
    state: &H,
    email: &str,
) -> Result<Option<StoredAuthEmailVerificationCode>, ContractError>
where
    H: PublicAuthHost,
{
    let key = auth_email_verification_key(state, email).await?;
    let raw = state
        .runtime()
        .kv_get(&key)
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))?;
    raw.map(|value| {
        serde_json::from_str::<StoredAuthEmailVerificationCode>(&value)
            .map_err(|err| ContractError::Internal(err.to_string()))
    })
    .transpose()
}

/// Whether a registration proof exists for `(email, verification_token)`.
pub async fn auth_email_is_verified<H>(
    state: &H,
    email: &str,
    verification_token: &str,
) -> Result<bool, ContractError>
where
    H: PublicAuthHost,
{
    let key = auth_email_registration_proof_key(state, email, verification_token).await?;
    state
        .runtime()
        .kv_exists(&key)
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))
}

pub async fn mark_auth_email_verified<H>(
    state: &H,
    email: &str,
    verification_token: &str,
) -> Result<bool, ContractError>
where
    H: PublicAuthHost,
{
    let key = auth_email_registration_proof_key(state, email, verification_token).await?;
    state
        .runtime()
        .kv_set(
            &key,
            "verified",
            Some(std::time::Duration::from_secs(AUTH_EMAIL_VERIFIED_TTL_SECS)),
        )
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))?;
    Ok(true)
}

pub async fn consume_auth_email_verification_code<H>(
    state: &H,
    email: &str,
) -> Result<Option<StoredAuthEmailVerificationCode>, ContractError>
where
    H: PublicAuthHost,
{
    let key = auth_email_verification_key(state, email).await?;
    state
        .runtime()
        .kv_take(&key)
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))?
        .map(|value| {
            serde_json::from_str::<StoredAuthEmailVerificationCode>(&value)
                .map_err(|err| ContractError::Internal(err.to_string()))
        })
        .transpose()
}

/// Take the registration proof, so it can be spent exactly once.
pub async fn consume_auth_email_registration_proof<H>(
    state: &H,
    email: &str,
    verification_token: &str,
) -> Result<bool, ContractError>
where
    H: PublicAuthHost,
{
    let key = auth_email_registration_proof_key(state, email, verification_token).await?;
    Ok(state
        .runtime()
        .kv_take(&key)
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))?
        .as_deref()
        == Some("verified"))
}

pub(crate) async fn clear_auth_email_pending_code<H>(
    state: &H,
    email: &str,
) -> Result<bool, ContractError>
where
    H: PublicAuthHost,
{
    let verification_key = auth_email_verification_key(state, email).await?;
    state
        .runtime()
        .kv_delete(&verification_key)
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))
}

pub async fn store_auth_email_verification_code<H>(
    state: &H,
    email: &str,
    code: &str,
    verification_token: &str,
    created_at: chrono::DateTime<chrono::Utc>,
    ttl_seconds: u64,
) -> Result<bool, ContractError>
where
    H: PublicAuthHost,
{
    let key = auth_email_verification_key(state, email).await?;
    let value = json!({
        "code_hash": auth_verification_code_hash(verification_token, code),
        "created_at": rfc3339_utc(created_at),
        "verification_token_hash": auth_verification_token_hash(verification_token),
    })
    .to_string();
    state
        .runtime()
        .kv_set(
            &key,
            value,
            Some(std::time::Duration::from_secs(ttl_seconds)),
        )
        .await
        .map_err(|err| ContractError::Internal(err.to_string()))?;
    Ok(true)
}

pub(crate) async fn read_auth_smtp_config<H>(
    state: &H,
) -> Result<Option<AuthSmtpConfig>, ContractError>
where
    H: PublicAuthHost,
{
    read_smtp_delivery_config(state).await
}

pub(crate) async fn auth_email_app_name<H>(state: &H) -> Result<String, ContractError>
where
    H: PublicAuthHost,
{
    let email_app_name = state
        .read_system_config_json_value("email_app_name")
        .await?;
    let site_name = state.read_system_config_json_value("site_name").await?;
    let smtp_from_name = state
        .read_system_config_json_value("smtp_from_name")
        .await?;
    Ok(system_config_string(email_app_name.as_ref())
        .or_else(|| system_config_string(site_name.as_ref()))
        .or_else(|| system_config_string(smtp_from_name.as_ref()))
        .unwrap_or_else(|| "Aether".to_string()))
}

pub(crate) async fn build_auth_verification_email<H>(
    state: &H,
    email: &str,
    code: &str,
    expire_minutes: i64,
) -> Result<AuthComposedEmail, ContractError>
where
    H: PublicAuthHost,
{
    let template = read_admin_email_template_payload(state, "verification")
        .await?
        .ok_or_else(|| {
            ContractError::Internal("verification email template missing".to_string())
        })?;
    let subject_template = template
        .get("subject")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("邮箱验证码");
    let html_template = template
        .get("html")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let app_name = auth_email_app_name(state).await?;
    let variables = std::collections::BTreeMap::from([
        ("app_name".to_string(), app_name.clone()),
        ("code".to_string(), code.to_string()),
        ("expire_minutes".to_string(), expire_minutes.to_string()),
        ("email".to_string(), email.to_string()),
    ]);
    let subject = render_auth_template_string(subject_template, &variables, false)?;
    let html_body = render_admin_email_template_html(html_template, &variables)?;
    let text_body = auth_build_verification_text_body(&app_name, email, code, expire_minutes);
    Ok(AuthComposedEmail {
        to_email: email.to_string(),
        subject,
        html_body,
        text_body,
    })
}

pub(crate) async fn send_auth_email<H>(
    state: &H,
    config: AuthSmtpConfig,
    email: AuthComposedEmail,
) -> Result<(), ContractError>
where
    H: PublicAuthHost,
{
    if state.record_auth_email_delivery(json!({
        "to_email": email.to_email.clone(),
        "subject": email.subject.clone(),
        "html_body": email.html_body.clone(),
        "text_body": email.text_body.clone(),
    })) {
        return Ok(());
    }

    send_smtp_email(config, email).await
}

pub(crate) async fn auth_registration_email_configured<H>(state: &H) -> Result<bool, ContractError>
where
    H: PublicAuthHost,
{
    Ok(read_smtp_delivery_config(state).await?.is_some())
}

#[cfg(test)]
mod tests {
    use super::{
        auth_email_registration_proof_key_with_secret, auth_email_verification_key_with_secret,
    };
    use sha2::{Digest, Sha256};

    /// Stands in for the host's `jwt_secret()`. The test asserts structural properties
    /// of the derivation (no plaintext identifier, keyed, domain-separated), all of
    /// which hold for any secret; it must not read the environment.
    const TEST_SECRET: &str = "aether-rust-test-jwt-secret-32-bytes-minimum";

    #[test]
    fn auth_email_runtime_keys_are_keyed_and_contain_no_plaintext_identifiers() {
        let email = "Alice+security@example.com";
        let token = "verification-token-security-test";
        let pending = auth_email_verification_key_with_secret(TEST_SECRET, email)
            .expect("pending key should build");
        let proof = auth_email_registration_proof_key_with_secret(TEST_SECRET, email, token)
            .expect("proof key should build");

        for key in [&pending, &proof] {
            assert!(!key.to_ascii_lowercase().contains("alice"));
            assert!(!key.contains("example.com"));
            assert!(!key.contains(token));
        }
        let plain_email_hash = hex::encode(Sha256::digest(email.to_ascii_lowercase()));
        assert!(!pending.contains(&plain_email_hash));
        assert_ne!(pending, proof);
    }
}
