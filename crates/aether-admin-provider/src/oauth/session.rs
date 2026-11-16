//! The two OAuth records the admin surface stores outside the catalogue, and the shape
//! of one raw OAuth HTTP response.
//!
//! `StoredAdminProviderOAuthState` and `StoredAdminProviderOAuthDeviceSession` are
//! field-for-field mirrors of the app's own ephemeral-store types. The crate cannot name the
//! app's types and the app cannot stop storing them, so the app's `impl ProviderHost`
//! converts on the way in and on the way out, as it does for
//! [`AdminProviderDeleteTask`](crate::host::AdminProviderDeleteTask).
//!
//! The `serde` attributes are carried verbatim: `#[serde(alias = …)]` on `created_at` keeps a
//! session written by the previous release readable for one deploy, and `serde(default)`
//! marks the fields a stored record may predate. Nothing here derives a Redis key.

use serde::{Deserialize, Serialize};

/// Extra time a device-session KV entry outlives the device code itself.
///
/// The Kiro IDC and xAI device flows add it to `expires_in` when they store the session, so a
/// poll that races the expiry still reads a session and gets "设备码已过期", not a 404.
pub const KIRO_DEVICE_AUTH_SESSION_TTL_BUFFER_SECS: u64 = 60;

/// One in-flight authorization: what `start` stored and `complete` redeems.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredAdminProviderOAuthState {
    pub nonce: String,
    pub key_id: String,
    pub provider_id: String,
    pub provider_type: String,
    pub pkce_verifier: Option<String>,
    #[serde(default)]
    pub expected_encrypted_auth_config: Option<String>,
    pub initiated_by_user_id: String,
    #[serde(default)]
    pub initiated_by_session_id: Option<String>,
    #[serde(default)]
    pub initiated_by_management_token_id: Option<String>,
    pub created_at: u64,
}

/// One in-flight device authorization (Kiro IDC, Kiro social, xAI device).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredAdminProviderOAuthDeviceSession {
    pub session_id: String,
    pub provider_id: String,
    pub initiated_by_user_id: String,
    pub initiated_by_session_id: Option<String>,
    pub initiated_by_management_token_id: Option<String>,
    pub region: String,
    pub client_id: String,
    pub client_secret: String,
    pub device_code: String,
    #[serde(default)]
    pub auth_type: Option<String>,
    #[serde(default)]
    pub social_provider: Option<String>,
    #[serde(default)]
    pub code_verifier: Option<String>,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    pub machine_id: Option<String>,
    pub interval: u64,
    pub expires_at_unix_secs: u64,
    pub status: String,
    pub proxy_node_id: Option<String>,
    /// Epoch seconds. Named `created_at` because the value is seconds even though
    /// the old field name said milliseconds; the alias keeps device sessions
    /// written by the previous release readable for one deploy.
    #[serde(alias = "created_at_unix_ms")]
    pub created_at: u64,
    pub key_id: Option<String>,
    pub email: Option<String>,
    pub replaced: bool,
    pub error_msg: Option<String>,
}

/// One raw OAuth HTTP response, as the process's OAuth transport returns it.
///
/// A mirror of the app's `AdminProviderOAuthHttpResponse`: three fields the device flows read.
/// `status` is an `http::StatusCode` because the app floors an unparseable one to `502`.
#[derive(Debug, Clone)]
pub struct ProviderOAuthHttpResponse {
    pub status: http::StatusCode,
    pub body_text: String,
    pub json_body: Option<serde_json::Value>,
}
