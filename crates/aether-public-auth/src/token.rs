//! The local-auth JWT: signing, decoding and the identity binding.
//!
//! The code is mirrored from `local_auth_token.rs`, which stays in the app
//! because it resolves its own secret:
//!
//! ```ignore
//! Err(std::env::VarError::NotPresent) => {
//!     #[cfg(test)] { Ok(TEST_JWT_SECRET.to_string()) }
//!     #[cfg(not(test))] { Err("JWT_SECRET_KEY 未配置".to_string()) }
//! }
//! ```
//!
//! `#[cfg(test)]` belongs to the crate being compiled, so a moved copy would
//! break every app test with "JWT_SECRET_KEY 未配置". Here the secret is a
//! parameter; both copies emit the same bytes and error strings.
//!
//! [`LocalAuthTokenType`] is mirrored, not re-exported: the app's enum is
//! `pub(crate)`, and `access` / `refresh` are the wire vocabulary.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use hmac::{KeyInit, Mac};
use serde_json::{Map, Value};

const INVALID_TOKEN: &str = "无效的Token";
const MAX_LOCAL_AUTH_TOKEN_BYTES: usize = 128 * 1024;
const MAX_LOCAL_AUTH_JWT_PART_BYTES: usize = 64 * 1024;

/// Which of the two tokens this is.
///
/// Part of the payload (`"type"`), so the two can never be swapped for one
/// another even though they are signed with the same secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalAuthTokenType {
    Access,
    Refresh,
}

impl LocalAuthTokenType {
    fn as_str(self) -> &'static str {
        match self {
            Self::Access => "access",
            Self::Refresh => "refresh",
        }
    }
}

fn base64url_encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn base64url_decode(value: &str) -> Result<Vec<u8>, String> {
    let max_encoded_len = MAX_LOCAL_AUTH_JWT_PART_BYTES
        .saturating_add(2)
        .checked_div(3)
        .unwrap_or(usize::MAX)
        .saturating_mul(4);
    if value.len() > max_encoded_len {
        return Err(INVALID_TOKEN.to_string());
    }
    let decoded = URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| INVALID_TOKEN.to_string())?;
    (decoded.len() <= MAX_LOCAL_AUTH_JWT_PART_BYTES)
        .then_some(decoded)
        .ok_or_else(|| INVALID_TOKEN.to_string())
}

fn non_empty_string_claim<'a>(payload: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    payload
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn local_auth_claims_are_valid(
    payload: &Map<String, Value>,
    token_type: LocalAuthTokenType,
) -> bool {
    if non_empty_string_claim(payload, "user_id").is_none()
        || non_empty_string_claim(payload, "session_id").is_none()
    {
        return false;
    }
    if !matches!(
        payload.get("created_at"),
        Some(Value::String(value)) if chrono::DateTime::parse_from_rfc3339(value).is_ok()
    ) {
        return false;
    }
    match token_type {
        LocalAuthTokenType::Access => non_empty_string_claim(payload, "role").is_some(),
        LocalAuthTokenType::Refresh => non_empty_string_claim(payload, "jti").is_some(),
    }
}

/// Sign `payload` into a `header.payload.signature` token of `token_type`.
pub fn create_local_auth_token(
    secret: &str,
    token_type: LocalAuthTokenType,
    mut payload: Map<String, Value>,
    expires_at: chrono::DateTime<chrono::Utc>,
) -> Result<String, String> {
    let header = serde_json::json!({ "alg": "HS256", "typ": "JWT" });
    payload.insert("exp".to_string(), serde_json::json!(expires_at.timestamp()));
    payload.insert("type".to_string(), serde_json::json!(token_type.as_str()));
    if !local_auth_claims_are_valid(&payload, token_type) {
        return Err("无法签发缺少必要身份声明的Token".to_string());
    }
    let header_segment = base64url_encode(
        &serde_json::to_vec(&header).map_err(|_| "无法序列化JWT header".to_string())?,
    );
    let payload_segment = base64url_encode(
        &serde_json::to_vec(&payload).map_err(|_| "无法序列化JWT payload".to_string())?,
    );
    let signing_input = format!("{header_segment}.{payload_segment}");
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| "JWT secret 无效".to_string())?;
    mac.update(signing_input.as_bytes());
    let signature = mac.finalize().into_bytes();
    Ok(format!(
        "{signing_input}.{}",
        base64url_encode(signature.as_slice())
    ))
}

/// Verify and decode a token, rejecting the wrong type, a bad signature and an
/// expired `exp`.
pub fn decode_local_auth_token(
    secret: &str,
    token: &str,
    expected_type: LocalAuthTokenType,
) -> Result<Map<String, Value>, String> {
    if token.len() > MAX_LOCAL_AUTH_TOKEN_BYTES {
        return Err(INVALID_TOKEN.to_string());
    }
    let mut parts = token.split('.');
    let (Some(header_segment), Some(payload_segment), Some(signature_segment)) =
        (parts.next(), parts.next(), parts.next())
    else {
        return Err(INVALID_TOKEN.to_string());
    };
    if header_segment.is_empty()
        || payload_segment.is_empty()
        || signature_segment.is_empty()
        || parts.next().is_some()
    {
        return Err(INVALID_TOKEN.to_string());
    }

    let signature = base64url_decode(signature_segment)?;
    if signature.len() != 32 {
        return Err(INVALID_TOKEN.to_string());
    }
    let signing_input = format!("{header_segment}.{payload_segment}");
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| "JWT secret 无效".to_string())?;
    mac.update(signing_input.as_bytes());
    mac.verify_slice(&signature)
        .map_err(|_| INVALID_TOKEN.to_string())?;

    let header_bytes = base64url_decode(header_segment)?;
    let header =
        serde_json::from_slice::<Value>(&header_bytes).map_err(|_| INVALID_TOKEN.to_string())?;
    if header.get("alg").and_then(Value::as_str) != Some("HS256")
        || header.get("typ").and_then(Value::as_str) != Some("JWT")
    {
        return Err(INVALID_TOKEN.to_string());
    }

    let payload_bytes = base64url_decode(payload_segment)?;
    let payload =
        serde_json::from_slice::<Value>(&payload_bytes).map_err(|_| INVALID_TOKEN.to_string())?;
    let payload = payload
        .as_object()
        .cloned()
        .ok_or_else(|| INVALID_TOKEN.to_string())?;
    let actual_type = payload
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if actual_type != expected_type.as_str() {
        return Err(format!(
            "Token类型错误: 期望 {}, 实际 {actual_type}",
            expected_type.as_str()
        ));
    }
    let exp = payload
        .get("exp")
        .and_then(Value::as_i64)
        .ok_or_else(|| INVALID_TOKEN.to_string())?;
    if exp <= chrono::Utc::now().timestamp() {
        return Err("Token已过期".to_string());
    }
    if !local_auth_claims_are_valid(&payload, expected_type) {
        return Err(INVALID_TOKEN.to_string());
    }
    Ok(payload)
}

/// Whether the claims still describe the same user row.
///
/// A token minted for a replaced account must not authenticate: the bound
/// `created_at` is what catches a re-created row that kept the id.
pub fn local_auth_token_identity_matches_user(
    payload: &Map<String, Value>,
    user: &aether_data_contracts::repository::users::StoredUserAuthRecord,
) -> bool {
    if non_empty_string_claim(payload, "user_id") != Some(user.id.as_str()) {
        return false;
    }

    // Access tokens carry the role used by downstream authorization checks.
    // Refresh tokens intentionally omit it, so only validate the claim when
    // present.  A present-but-malformed role must never be treated as absent.
    if let Some(token_role) = payload.get("role") {
        if token_role.as_str() != Some(user.role.as_str()) {
            return false;
        }
    }

    if let Some(token_email) = payload.get("email") {
        match (token_email.as_str(), user.email.as_deref()) {
            (Some(token_email), Some(email)) if token_email == email => {}
            (None, None) if token_email.is_null() => {}
            _ => return false,
        }
    }

    match (payload.get("created_at"), user.created_at) {
        (Some(Value::String(token_created_at)), Some(user_created_at)) => {
            let Ok(token_created_at) = chrono::DateTime::parse_from_rfc3339(token_created_at)
            else {
                return false;
            };
            let token_created_at = token_created_at.with_timezone(&chrono::Utc);
            user_created_at == token_created_at
        }
        _ => false,
    }
}
