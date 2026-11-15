//! Identity OAuth state: single-use nonce records carried between the authorize redirect
//! and the provider callback.
//!
//! The record is sealed with the host's runtime secret envelope and stored in the host's
//! runtime KV under a hashed key, so neither the nonce nor the PKCE verifier is readable
//! from a KV dump. Both of those belong to the host, which is why the functions here are
//! parameterised by [`OAuthStateKv`] and [`OAuthStateSecretSealer`] instead of naming the
//! gateway state.
//!
//! The key derivation, the record shape and the validation are pure and are public so the
//! app can keep testing the security properties through its own paths.

use aether_contracts::ContractError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::core::{current_unix_secs, generate_oauth_nonce};

use super::ports::{OAuthStateKv, OAuthStateSecretSealer};

const IDENTITY_OAUTH_STATE_TTL_SECS: u64 = 10 * 60;
/// Secret purpose of a state record bound to its own nonce.
pub const IDENTITY_OAUTH_STATE_SECRET_PURPOSE: &str = "identity-oauth-state";
const IDENTITY_OAUTH_STATE_MAX_CLOCK_SKEW_SECS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityOAuthStateMode {
    Login,
    Bind,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredIdentityOAuthState {
    pub nonce: String,
    pub provider_type: String,
    pub mode: IdentityOAuthStateMode,
    pub client_device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_binding_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pkce_verifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bind_session_id: Option<String>,
    pub created_at: u64,
}

impl std::fmt::Debug for StoredIdentityOAuthState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredIdentityOAuthState")
            .field("nonce", &"[REDACTED]")
            .field("provider_type", &self.provider_type)
            .field("mode", &self.mode)
            .field("client_device_id", &"[REDACTED]")
            .field("browser_binding_hash", &"[REDACTED]")
            .field("pkce_verifier", &"[REDACTED]")
            .field("bind_user_id", &"[REDACTED]")
            .field("bind_session_id", &"[REDACTED]")
            .field("created_at", &self.created_at)
            .finish()
    }
}

impl StoredIdentityOAuthState {
    pub fn login(
        provider_type: impl Into<String>,
        client_device_id: impl Into<String>,
        pkce_verifier: Option<String>,
        browser_binding_hash: Option<String>,
    ) -> Self {
        Self {
            nonce: generate_oauth_nonce(),
            provider_type: provider_type.into(),
            mode: IdentityOAuthStateMode::Login,
            client_device_id: client_device_id.into(),
            browser_binding_hash,
            pkce_verifier,
            bind_user_id: None,
            bind_session_id: None,
            created_at: current_unix_secs(),
        }
    }

    pub fn bind(
        provider_type: impl Into<String>,
        client_device_id: impl Into<String>,
        pkce_verifier: Option<String>,
        browser_binding_hash: String,
        user_id: impl Into<String>,
        session_id: impl Into<String>,
    ) -> Self {
        Self {
            nonce: generate_oauth_nonce(),
            provider_type: provider_type.into(),
            mode: IdentityOAuthStateMode::Bind,
            client_device_id: client_device_id.into(),
            browser_binding_hash: Some(browser_binding_hash),
            pkce_verifier,
            bind_user_id: Some(user_id.into()),
            bind_session_id: Some(session_id.into()),
            created_at: current_unix_secs(),
        }
    }
}

/// KV key of a state record: hashed, so the nonce is not enumerable from a key
/// listing either.
pub fn identity_oauth_state_storage_key(nonce: &str) -> String {
    format!(
        "identity_oauth_state:sha256:{}",
        hex::encode(Sha256::digest(nonce.trim().as_bytes()))
    )
}

/// Secret purpose of a state record bound to its own nonce.
pub fn identity_oauth_state_secret_purpose(nonce: &str) -> String {
    format!(
        "{IDENTITY_OAUTH_STATE_SECRET_PURPOSE}:sha256:{}",
        hex::encode(Sha256::digest(nonce.trim().as_bytes()))
    )
}

fn legacy_identity_oauth_state_storage_key(nonce: &str) -> String {
    format!("identity_oauth_state:{}", nonce.trim())
}

/// Whether `nonce` has the shape [`generate_oauth_nonce`] produces.
pub fn is_generated_oauth_nonce(nonce: &str) -> bool {
    let nonce = nonce.trim();
    nonce.len() == 64
        && nonce
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub async fn save_identity_oauth_state(
    state: &(impl OAuthStateKv + OAuthStateSecretSealer + ?Sized),
    record: &StoredIdentityOAuthState,
) -> Result<(), ContractError> {
    let key = identity_oauth_state_storage_key(&record.nonce);
    let plaintext =
        serde_json::to_string(record).map_err(|err| ContractError::Internal(err.to_string()))?;
    let purpose = identity_oauth_state_secret_purpose(&record.nonce);
    let value = state.seal_secret(&purpose, &plaintext).ok_or_else(|| {
        ContractError::Internal("identity OAuth state encryption unavailable".to_string())
    })?;
    state
        .kv_setex(&key, &value, IDENTITY_OAUTH_STATE_TTL_SECS)
        .await
}

pub async fn consume_identity_oauth_state(
    state: &(impl OAuthStateKv + OAuthStateSecretSealer + ?Sized),
    nonce: &str,
) -> Result<Option<StoredIdentityOAuthState>, ContractError> {
    let key = identity_oauth_state_storage_key(nonce);
    let raw = match state.kv_getdel(&key).await? {
        Some(value) => Some(value),
        None if is_generated_oauth_nonce(nonce) => {
            state
                .kv_getdel(&legacy_identity_oauth_state_storage_key(nonce))
                .await?
        }
        None => None,
    };
    raw.map(|value| decode_identity_oauth_state(state, nonce, &value))
        .transpose()
}

pub async fn load_identity_oauth_state(
    state: &(impl OAuthStateKv + OAuthStateSecretSealer + ?Sized),
    nonce: &str,
) -> Result<Option<StoredIdentityOAuthState>, ContractError> {
    let key = identity_oauth_state_storage_key(nonce);
    let raw = match state.kv_get(&key).await? {
        Some(value) => Some(value),
        None if is_generated_oauth_nonce(nonce) => {
            state
                .kv_get(&legacy_identity_oauth_state_storage_key(nonce))
                .await?
        }
        None => None,
    };
    raw.map(|value| decode_identity_oauth_state(state, nonce, &value))
        .transpose()
}

/// Open and validate a stored record against the nonce from the callback.
pub fn decode_identity_oauth_state(
    state: &(impl OAuthStateSecretSealer + ?Sized),
    expected_nonce: &str,
    stored: &str,
) -> Result<StoredIdentityOAuthState, ContractError> {
    let expected_nonce = expected_nonce.trim();
    let purpose = identity_oauth_state_secret_purpose(expected_nonce);
    let plaintext = state
        .open_secret(&purpose, stored)
        // States created immediately before a rolling upgrade still live under
        // the legacy key and were sealed with the fixed purpose.  They remain
        // safe to accept for their short TTL because the decoded record is
        // checked against the callback nonce and all authority-bearing fields
        // below.
        .or_else(|| state.open_secret(IDENTITY_OAUTH_STATE_SECRET_PURPOSE, stored))
        .ok_or_else(state_invalid)?;
    let record = serde_json::from_str::<StoredIdentityOAuthState>(&plaintext)
        .map_err(|err| ContractError::Internal(err.to_string()))?;
    validate_identity_oauth_state(expected_nonce, &record)?;
    Ok(record)
}

/// Reject a decoded record unless every authority-bearing field is well formed.
pub fn validate_identity_oauth_state(
    expected_nonce: &str,
    record: &StoredIdentityOAuthState,
) -> Result<(), ContractError> {
    if !is_generated_oauth_nonce(expected_nonce)
        || record.nonce != expected_nonce
        || !is_generated_oauth_nonce(&record.nonce)
        || record.provider_type.trim().is_empty()
        || record.provider_type != record.provider_type.trim().to_ascii_lowercase()
        || record.client_device_id.trim().is_empty()
        || !record
            .browser_binding_hash
            .as_deref()
            .is_some_and(is_lower_hex_sha256)
        || !record
            .pkce_verifier
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
    {
        return Err(state_invalid());
    }

    let mode_is_valid = match record.mode {
        IdentityOAuthStateMode::Login => {
            record.bind_user_id.is_none() && record.bind_session_id.is_none()
        }
        IdentityOAuthStateMode::Bind => {
            record
                .bind_user_id
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
                && record
                    .bind_session_id
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
        }
    };
    let now = current_unix_secs();
    let time_is_valid = record.created_at
        <= now.saturating_add(IDENTITY_OAUTH_STATE_MAX_CLOCK_SKEW_SECS)
        && now.saturating_sub(record.created_at) <= IDENTITY_OAUTH_STATE_TTL_SECS;
    if !mode_is_valid || !time_is_valid {
        return Err(state_invalid());
    }
    Ok(())
}

pub fn is_lower_hex_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn state_invalid() -> ContractError {
    ContractError::Internal("identity OAuth state is invalid".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;

    /// Stand-in for the host ports.
    ///
    /// The KV half is unreachable on purpose: decoding never touches the KV, so
    /// these tests fail loudly if that ever changes. The sealer mirrors the
    /// property the real envelope has to guarantee — the ciphertext only opens
    /// under the purpose it was sealed with.
    struct TestHost;

    #[async_trait]
    impl OAuthStateKv for TestHost {
        async fn kv_get(&self, _key: &str) -> Result<Option<String>, ContractError> {
            unreachable!("decoding never reads the KV")
        }

        async fn kv_getdel(&self, _key: &str) -> Result<Option<String>, ContractError> {
            unreachable!("decoding never reads the KV")
        }

        async fn kv_setex(
            &self,
            _key: &str,
            _value: &str,
            _ttl_seconds: u64,
        ) -> Result<(), ContractError> {
            unreachable!("decoding never writes the KV")
        }
    }

    impl OAuthStateSecretSealer for TestHost {
        fn seal_secret(&self, purpose: &str, plaintext: &str) -> Option<String> {
            Some(format!("{purpose}\0{plaintext}"))
        }

        fn open_secret(&self, purpose: &str, stored: &str) -> Option<String> {
            stored
                .strip_prefix(&format!("{purpose}\0"))
                .map(str::to_string)
        }
    }

    #[test]
    fn identity_oauth_state_ciphertext_is_bound_to_its_nonce() {
        let record = StoredIdentityOAuthState::login(
            "linuxdo",
            "device-1",
            Some("pkce-verifier".to_string()),
            Some("a".repeat(64)),
        );
        let plaintext = serde_json::to_string(&record).expect("state should serialize");
        let sealed = TestHost
            .seal_secret(
                &identity_oauth_state_secret_purpose(&record.nonce),
                &plaintext,
            )
            .expect("state should seal");

        assert_eq!(
            decode_identity_oauth_state(&TestHost, &record.nonce, &sealed)
                .expect("matching state should open"),
            record
        );
        assert!(decode_identity_oauth_state(&TestHost, &"b".repeat(64), &sealed).is_err());
    }

    #[test]
    fn identity_oauth_state_debug_redacts_authorization_material() {
        let record = StoredIdentityOAuthState::login(
            "linuxdo",
            "debug-secret-device",
            Some("debug-secret-pkce".to_string()),
            Some("debug-secret-binding-hash".to_string()),
        );
        let nonce = record.nonce.clone();
        let rendered = format!("{record:?}");

        for secret in [
            nonce.as_str(),
            "debug-secret-device",
            "debug-secret-pkce",
            "debug-secret-binding-hash",
        ] {
            assert!(!rendered.contains(secret), "Debug output leaked {secret}");
        }
        assert!(rendered.contains("[REDACTED]"));
        assert!(rendered.contains("linuxdo"));
    }

    #[test]
    fn identity_oauth_state_accepts_valid_legacy_ciphertext_during_ttl_window() {
        let record = StoredIdentityOAuthState::login(
            "linuxdo",
            "device-1",
            Some("pkce-verifier".to_string()),
            Some("a".repeat(64)),
        );
        let plaintext = serde_json::to_string(&record).expect("state should serialize");
        let sealed = TestHost
            .seal_secret(IDENTITY_OAUTH_STATE_SECRET_PURPOSE, &plaintext)
            .expect("legacy state should seal");

        assert_eq!(
            decode_identity_oauth_state(&TestHost, &record.nonce, &sealed)
                .expect("valid legacy state should open"),
            record
        );
        assert!(decode_identity_oauth_state(&TestHost, &"b".repeat(64), &sealed).is_err());
    }

    #[test]
    fn identity_oauth_state_rejects_mode_field_confusion() {
        let mut record = StoredIdentityOAuthState::login(
            "linuxdo",
            "device-1",
            Some("pkce-verifier".to_string()),
            Some("a".repeat(64)),
        );
        record.bind_user_id = Some("unexpected-user".to_string());
        let plaintext = serde_json::to_string(&record).expect("state should serialize");
        let sealed = TestHost
            .seal_secret(
                &identity_oauth_state_secret_purpose(&record.nonce),
                &plaintext,
            )
            .expect("state should seal");

        assert!(decode_identity_oauth_state(&TestHost, &record.nonce, &sealed).is_err());
    }
}
