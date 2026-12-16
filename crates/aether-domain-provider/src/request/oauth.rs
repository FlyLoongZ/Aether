//! The three ephemeral OAuth stores and the Kiro IDC device calls.
//!
//! Five routes read or write these (`start`, `complete`, the task-status reads, `device/authorize`,
//! `device/poll`), and the batch workers write the task payloads. Every record lives in the runtime
//! KV, not the data layer, because it is a cache entry with a TTL rather than durable state. It is
//! sealed under a purpose derived from its storage key, so a ciphertext cannot be moved between
//! records; each store validates the id, seals and writes, then reads, opens and validates again.
//! The derivations are [`super::oauth_store`]'s copy of the app's; the records are mirrors.
//!
//! Each write also reports itself through `record_provider_oauth_ephemeral_for_tests`, since the
//! app's `cfg(test)` echo maps cannot move into a crate. The Kiro device calls project every
//! upstream answer onto a closed vocabulary, so only the OAuth code reaches the console.

use crate::host::{ProviderHost, ProviderOAuthEphemeralStore};
use crate::oauth::errors::build_internal_control_error_response;
use crate::oauth::session::{
    ProviderOAuthHttpResponse, StoredAdminProviderOAuthDeviceSession, StoredAdminProviderOAuthState,
};
use crate::request::oauth_store::{
    build_provider_oauth_batch_task_status_payload, provider_oauth_batch_task_secret_purpose,
    provider_oauth_batch_task_storage_key, provider_oauth_device_session_secret_purpose,
    provider_oauth_device_session_storage_key, provider_oauth_state_storage_key,
    PROVIDER_OAUTH_BATCH_TASK_TTL_SECS, PROVIDER_OAUTH_STATE_TTL_SECS,
};
use aether_admin_api::AdminAppState;
use aether_admin_observability::host::data_layer_error;
use aether_contracts::{ContractError, ProxySnapshot};
use aether_system_config::{
    open_runtime_secret_payload, seal_runtime_secret_payload, SecretKeyRing,
};
use axum::body::Body;
use axum::http;
use axum::response::Response;
use serde_json::{json, Value};
use std::time::Duration;
use url::Url;

const KIRO_IDC_AMZ_USER_AGENT: &str = "aws-sdk-js/3.738.0 ua/2.1 os/other lang/js md/browser#unknown_unknown api/sso-oidc#3.738.0 m/E KiroIDE";
const ADMIN_PROVIDER_OAUTH_STATE_SECRET_PURPOSE: &str = "provider-oauth-state";
const ADMIN_PROVIDER_OAUTH_STATE_MAX_CLOCK_SKEW_SECS: u64 = 60;

/// The purpose one authorization record is sealed under.
///
/// `provider-oauth-state:<storage key>`, and the storage key already hashes the nonce, so the
/// purpose carries no reusable credential while binding the ciphertext to one record.
pub fn admin_provider_oauth_state_secret_purpose(nonce: &str) -> String {
    format!(
        "{ADMIN_PROVIDER_OAUTH_STATE_SECRET_PURPOSE}:{}",
        provider_oauth_state_storage_key(nonce.trim())
    )
}

/// A generated nonce is 64 lowercase hex characters.
fn is_generated_admin_provider_oauth_nonce(nonce: &str) -> bool {
    let nonce = nonce.trim();
    nonce.len() == 64
        && nonce
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Open one authorization record and validate it.
///
/// `rings` rather than the handle, because the ring is the only host state this needs, which keeps the
/// function callable from a test holding a bare `SecretKeyRing`.
pub fn decode_admin_provider_oauth_state(
    rings: &dyn SecretKeyRing,
    expected_nonce: &str,
    stored: &str,
) -> Result<StoredAdminProviderOAuthState, ContractError> {
    let expected_nonce = expected_nonce.trim();
    let purpose = admin_provider_oauth_state_secret_purpose(expected_nonce);
    let plaintext = open_runtime_secret_payload(rings, &purpose, stored)
        .ok_or_else(invalid_admin_provider_oauth_state_error)?;
    let record = serde_json::from_str::<StoredAdminProviderOAuthState>(&plaintext)
        .map_err(|_| invalid_admin_provider_oauth_state_error())?;
    validate_admin_provider_oauth_state(expected_nonce, &record)?;
    Ok(record)
}

fn invalid_admin_provider_oauth_state_error() -> ContractError {
    ContractError::Client {
        status: http::StatusCode::BAD_REQUEST.as_u16(),
        message: "provider OAuth state is invalid".to_string(),
    }
}

fn invalid_admin_provider_oauth_device_session_error() -> ContractError {
    ContractError::Client {
        status: http::StatusCode::BAD_REQUEST.as_u16(),
        message: "provider OAuth device session is invalid".to_string(),
    }
}

/// An id fit for a KV key and a log line: bounded, printable, no separators that
/// could confuse a key namespace.
fn is_valid_admin_provider_oauth_ephemeral_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
}

fn optional_identity_is_invalid(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim().is_empty() || value != value.trim())
}

/// Does this device session describe a record this process could have written?
///
/// The `authorized` arm must name the key it produced, because the poll route hands that id
/// straight to the key read.
fn validate_admin_provider_oauth_device_session(
    expected_session_id: &str,
    record: &StoredAdminProviderOAuthDeviceSession,
) -> Result<(), ContractError> {
    let raw_expected_session_id = expected_session_id;
    let expected_session_id = expected_session_id.trim();
    if raw_expected_session_id != expected_session_id
        || !is_valid_admin_provider_oauth_ephemeral_id(expected_session_id)
        || record.session_id != expected_session_id
        || !is_valid_admin_provider_oauth_ephemeral_id(&record.session_id)
        || record.provider_id.trim().is_empty()
        || record.provider_id != record.provider_id.trim()
        || record.initiated_by_user_id.trim().is_empty()
        || record.initiated_by_user_id != record.initiated_by_user_id.trim()
        || optional_identity_is_invalid(record.initiated_by_session_id.as_deref())
        || optional_identity_is_invalid(record.initiated_by_management_token_id.as_deref())
        || (record.initiated_by_session_id.is_none()
            && record.initiated_by_management_token_id.is_none())
        || !matches!(
            record.status.as_str(),
            "pending" | "authorized" | "expired" | "error"
        )
        || record.created_at == 0
        || record.expires_at_unix_secs < record.created_at
        || (record.status == "authorized"
            && record
                .key_id
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty))
    {
        return Err(invalid_admin_provider_oauth_device_session_error());
    }
    Ok(())
}

/// Open one device session and validate it. `rings`, not the handle — see
/// [`decode_admin_provider_oauth_state`].
pub fn decode_admin_provider_oauth_device_session(
    rings: &dyn SecretKeyRing,
    expected_session_id: &str,
    stored: &str,
) -> Result<StoredAdminProviderOAuthDeviceSession, ContractError> {
    let purpose = provider_oauth_device_session_secret_purpose(expected_session_id);
    let plaintext = open_runtime_secret_payload(rings, &purpose, stored)
        .ok_or_else(invalid_admin_provider_oauth_device_session_error)?;
    let record = serde_json::from_str::<StoredAdminProviderOAuthDeviceSession>(&plaintext)
        .map_err(|_| invalid_admin_provider_oauth_device_session_error())?;
    validate_admin_provider_oauth_device_session(expected_session_id, &record)?;
    Ok(record)
}

/// Open one batch task payload. `rings`, not the handle, as above.
///
/// An unopenable payload is `Internal`, not `400`: this process's own worker wrote it, so
/// failing to open it is a broken record, not a bad request.
pub fn decode_admin_provider_oauth_batch_task(
    rings: &dyn SecretKeyRing,
    expected_task_id: &str,
    stored: &str,
) -> Result<Value, ContractError> {
    let invalid = || ContractError::Internal("provider OAuth batch task is invalid".to_string());
    let purpose = provider_oauth_batch_task_secret_purpose(expected_task_id);
    let plaintext = open_runtime_secret_payload(rings, &purpose, stored).ok_or_else(invalid)?;
    let parsed = serde_json::from_str::<Value>(&plaintext).map_err(|_| invalid())?;
    let state = parsed.as_object().ok_or_else(invalid)?;
    if state.get("task_id").and_then(Value::as_str) != Some(expected_task_id) {
        return Err(invalid());
    }
    Ok(parsed)
}

/// Does this authorization record describe one this process could have written? The TTL is
/// re-checked here rather than trusted to the KV, so a record that outlived it is refused even if
/// the store still has it, and a `created_at` in the future is refused beyond one minute of clock
/// skew.
fn validate_admin_provider_oauth_state(
    expected_nonce: &str,
    record: &StoredAdminProviderOAuthState,
) -> Result<(), ContractError> {
    let invalid = invalid_admin_provider_oauth_state_error;
    if !is_generated_admin_provider_oauth_nonce(expected_nonce)
        || record.nonce != expected_nonce
        || !is_generated_admin_provider_oauth_nonce(&record.nonce)
        || record.provider_id.trim().is_empty()
        || record.provider_id != record.provider_id.trim()
        || record.provider_type.trim().is_empty()
        || record.provider_type != record.provider_type.trim().to_ascii_lowercase()
        || record.initiated_by_user_id.trim().is_empty()
        || record.initiated_by_user_id != record.initiated_by_user_id.trim()
        || record
            .pkce_verifier
            .as_deref()
            .is_some_and(|value| value.trim().is_empty())
        || record
            .initiated_by_session_id
            .as_deref()
            .is_some_and(|value| value.trim().is_empty())
        || record
            .initiated_by_management_token_id
            .as_deref()
            .is_some_and(|value| value.trim().is_empty())
        || (record.initiated_by_session_id.is_none()
            && record.initiated_by_management_token_id.is_none())
    {
        return Err(invalid());
    }
    let now = aether_domain_values::provider::state::current_unix_secs();
    if record.created_at > now.saturating_add(ADMIN_PROVIDER_OAUTH_STATE_MAX_CLOCK_SKEW_SECS)
        || now.saturating_sub(record.created_at) > PROVIDER_OAUTH_STATE_TTL_SECS
    {
        return Err(invalid());
    }
    Ok(())
}

/// Store one authorization record and answer with its nonce.
///
/// The host's `save_provider_oauth_state` forwards here, and the crate's `oauth` dispatch spells
/// it as a host method.
pub async fn save_provider_oauth_state<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key_id: &str,
    provider_id: &str,
    provider_type: &str,
    pkce_verifier: Option<&str>,
    expected_encrypted_auth_config: Option<&str>,
    initiated_by_user_id: &str,
    initiated_by_session_id: Option<&str>,
    initiated_by_management_token_id: Option<&str>,
) -> Result<String, ContractError> {
    let nonce = aether_domain_values::provider::state::generate_provider_oauth_nonce();
    let record = StoredAdminProviderOAuthState {
        nonce: nonce.clone(),
        key_id: key_id.to_string(),
        provider_id: provider_id.to_string(),
        provider_type: provider_type.to_string(),
        pkce_verifier: pkce_verifier.map(ToOwned::to_owned),
        expected_encrypted_auth_config: expected_encrypted_auth_config.map(ToOwned::to_owned),
        initiated_by_user_id: initiated_by_user_id.to_string(),
        initiated_by_session_id: initiated_by_session_id.map(ToOwned::to_owned),
        initiated_by_management_token_id: initiated_by_management_token_id.map(ToOwned::to_owned),
        created_at: aether_domain_values::provider::state::current_unix_secs(),
    };
    validate_admin_provider_oauth_state(&nonce, &record)?;
    let key = provider_oauth_state_storage_key(&nonce);
    let value =
        serde_json::to_string(&record).map_err(|err| ContractError::Internal(err.to_string()))?;
    let purpose = admin_provider_oauth_state_secret_purpose(&nonce);
    let sealed =
        seal_runtime_secret_payload(state.provider_ops_secret_key_ring(), &purpose, &value)
            .ok_or_else(|| {
                ContractError::Internal("provider OAuth state encryption unavailable".to_string())
            })?;
    state
        .runtime()
        .kv_set(
            &key,
            sealed,
            Some(Duration::from_secs(PROVIDER_OAUTH_STATE_TTL_SECS)),
        )
        .await
        .map_err(data_layer_error)?;
    state.record_provider_oauth_ephemeral_for_tests(
        ProviderOAuthEphemeralStore::State,
        &key,
        &value,
    );
    Ok(nonce)
}

/// Read and delete one authorization record.
///
/// The host's `consume_provider_oauth_state` forwards here; `complete` peeks with the read below
/// first, so a double-submitted callback is rejected.
pub async fn consume_provider_oauth_state<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    nonce: &str,
) -> Result<Option<StoredAdminProviderOAuthState>, ContractError> {
    let key = provider_oauth_state_storage_key(nonce);
    let raw = state
        .runtime()
        .kv_take(&key)
        .await
        .map_err(data_layer_error)?;
    raw.map(|value| {
        decode_admin_provider_oauth_state(state.provider_ops_secret_key_ring(), nonce, &value)
    })
    .transpose()
}

/// Read one authorization record without consuming it.
///
/// The host's `load_provider_oauth_state` forwards here.
pub async fn load_provider_oauth_state<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    nonce: &str,
) -> Result<Option<StoredAdminProviderOAuthState>, ContractError> {
    let key = provider_oauth_state_storage_key(nonce);
    let raw = state
        .runtime()
        .kv_get(&key)
        .await
        .map_err(data_layer_error)?;
    raw.map(|value| {
        decode_admin_provider_oauth_state(state.provider_ops_secret_key_ring(), nonce, &value)
    })
    .transpose()
}

/// Store one batch, cookie or agent-identity task payload.
///
/// The host's `save_provider_oauth_batch_task_payload` forwards here.
pub async fn save_provider_oauth_batch_task_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    task_id: &str,
    task_state: &Value,
) -> Result<(), ContractError> {
    let Some(state_object) = task_state.as_object() else {
        return Err(ContractError::Internal(
            "provider OAuth batch task is invalid".to_string(),
        ));
    };
    if !is_valid_admin_provider_oauth_ephemeral_id(task_id)
        || state_object.get("task_id").and_then(Value::as_str) != Some(task_id)
        || state_object
            .get("provider_id")
            .and_then(Value::as_str)
            .is_none_or(|value| value.trim().is_empty() || value != value.trim())
    {
        return Err(ContractError::Internal(
            "provider OAuth batch task is invalid".to_string(),
        ));
    }
    let key = provider_oauth_batch_task_storage_key(task_id);
    let serialized = serde_json::to_string(task_state)
        .map_err(|err| ContractError::Internal(err.to_string()))?;
    let purpose = provider_oauth_batch_task_secret_purpose(task_id);
    let sealed =
        seal_runtime_secret_payload(state.provider_ops_secret_key_ring(), &purpose, &serialized)
            .ok_or_else(|| {
                ContractError::Internal(
                    "provider OAuth batch task encryption unavailable".to_string(),
                )
            })?;

    state
        .runtime()
        .kv_set(
            &key,
            sealed,
            Some(Duration::from_secs(PROVIDER_OAUTH_BATCH_TASK_TTL_SECS)),
        )
        .await
        .map_err(data_layer_error)?;
    state.record_provider_oauth_ephemeral_for_tests(
        ProviderOAuthEphemeralStore::BatchTask,
        &key,
        &serialized,
    );
    Ok(())
}

/// Read one task payload back, with its status projection applied. A payload that belongs to
/// another provider answers `Ok(None)`: the status route renders "任务不存在或已过期" for both that and "not
/// found", because telling them apart would confirm that a task id exists elsewhere.
pub async fn read_provider_oauth_batch_task_payload<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider_id: &str,
    task_id: &str,
) -> Result<Option<Value>, ContractError> {
    if provider_id.trim().is_empty()
        || provider_id != provider_id.trim()
        || !is_valid_admin_provider_oauth_ephemeral_id(task_id)
    {
        return Ok(None);
    }
    let key = provider_oauth_batch_task_storage_key(task_id);
    let raw = state
        .runtime()
        .kv_get(&key)
        .await
        .map_err(data_layer_error)?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    let parsed = decode_admin_provider_oauth_batch_task(
        state.provider_ops_secret_key_ring(),
        task_id,
        &raw,
    )?;
    let Some(state_object) = parsed.as_object() else {
        unreachable!("validated provider OAuth batch task must be an object");
    };
    if state_object
        .get("provider_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        != provider_id
    {
        return Ok(None);
    }
    Ok(Some(build_provider_oauth_batch_task_status_payload(
        provider_id,
        state_object,
    )))
}

/// Store one device-authorization session.
///
/// `Err` is a rendered response: `400` for a session this process could not have written, `503` for an
/// unavailable store. The host's `save_provider_oauth_device_session` forwards here.
pub async fn save_provider_oauth_device_session<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    session_id: &str,
    session: &StoredAdminProviderOAuthDeviceSession,
    ttl_seconds: u64,
) -> Result<(), Response<Body>> {
    if validate_admin_provider_oauth_device_session(session_id, session).is_err() {
        return Err(build_internal_control_error_response(
            http::StatusCode::BAD_REQUEST,
            "provider oauth device session is invalid",
        ));
    }
    let key = provider_oauth_device_session_storage_key(session_id);
    let value = serde_json::to_string(session).map_err(|_| {
        build_internal_control_error_response(
            http::StatusCode::SERVICE_UNAVAILABLE,
            "provider oauth runtime unavailable",
        )
    })?;
    let purpose = provider_oauth_device_session_secret_purpose(session_id);
    let sealed =
        seal_runtime_secret_payload(state.provider_ops_secret_key_ring(), &purpose, &value)
            .ok_or_else(|| {
                build_internal_control_error_response(
                    http::StatusCode::SERVICE_UNAVAILABLE,
                    "provider oauth session encryption unavailable",
                )
            })?;
    state
        .runtime()
        .kv_set(&key, sealed, Some(Duration::from_secs(ttl_seconds)))
        .await
        .map_err(|_| {
            build_internal_control_error_response(
                http::StatusCode::SERVICE_UNAVAILABLE,
                "provider oauth runtime unavailable",
            )
        })?;
    state.record_provider_oauth_ephemeral_for_tests(
        ProviderOAuthEphemeralStore::DeviceSession,
        &key,
        &value,
    );
    Ok(())
}

/// Read one device session back.
///
/// A malformed id is a `400`; a missing session is `Ok(None)`, which the poll route renders as `status:
/// "expired"`, the answer a console needs after a restart.
pub async fn read_provider_oauth_device_session<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    session_id: &str,
) -> Result<Option<StoredAdminProviderOAuthDeviceSession>, ContractError> {
    if session_id != session_id.trim() || !is_valid_admin_provider_oauth_ephemeral_id(session_id) {
        return Err(invalid_admin_provider_oauth_device_session_error());
    }
    let key = provider_oauth_device_session_storage_key(session_id);
    let raw = state
        .runtime()
        .kv_get(&key)
        .await
        .map_err(data_layer_error)?;
    raw.map(|value| {
        decode_admin_provider_oauth_device_session(
            state.provider_ops_secret_key_ring(),
            session_id,
            &value,
        )
    })
    .transpose()
}

/// Kiro IDC: register one OIDC client for a device authorization.
///
/// The host's `register_admin_kiro_device_oidc_client` forwards here.
pub async fn register_admin_kiro_device_oidc_client<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    region: &str,
    start_url: &str,
    proxy: Option<ProxySnapshot>,
) -> Result<Value, Response<Body>> {
    let region = aether_provider_transport::kiro::normalize_kiro_region(region);
    let payload = post_kiro_device_oidc_json(
        state,
        "kiro_device_register",
        format!("https://oidc.{region}.amazonaws.com/client/register"),
        json!({
            "clientName": "Aether Gateway",
            "clientType": "public",
            "scopes": [
                "codewhisperer:completions",
                "codewhisperer:analysis",
                "codewhisperer:conversations",
                "codewhisperer:transformations",
                "codewhisperer:taskassist"
            ],
            "grantTypes": [
                "urn:ietf:params:oauth:grant-type:device_code",
                "refresh_token"
            ],
            "issuerUrl": start_url,
        }),
        proxy,
    )
    .await?;
    if payload
        .get("_error")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let error_code = kiro_device_oidc_error_code(&payload);
        return Err(build_internal_control_error_response(
            http::StatusCode::BAD_REQUEST,
            format!("注册 OIDC 客户端失败: {error_code}"),
        ));
    }
    Ok(payload)
}

/// Kiro IDC: start the device authorization for a registered client.
///
/// The host's `start_admin_kiro_device_authorization` forwards here.
pub async fn start_admin_kiro_device_authorization<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    region: &str,
    client_id: &str,
    client_secret: &str,
    start_url: &str,
    proxy: Option<ProxySnapshot>,
) -> Result<Value, Response<Body>> {
    let region = aether_provider_transport::kiro::normalize_kiro_region(region);
    let payload = post_kiro_device_oidc_json(
        state,
        "kiro_device_authorize",
        format!("https://oidc.{region}.amazonaws.com/device_authorization"),
        json!({
            "clientId": client_id,
            "clientSecret": client_secret,
            "startUrl": start_url,
        }),
        proxy,
    )
    .await?;
    if payload
        .get("_error")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let error_code = kiro_device_oidc_error_code(&payload);
        return Err(build_internal_control_error_response(
            http::StatusCode::BAD_REQUEST,
            format!("发起设备授权失败: {error_code}"),
        ));
    }
    Ok(payload)
}

/// Kiro IDC: poll the device token once.
///
/// Answers `Ok` even for a projected upstream error, because the poll loop branches on the
/// payload's `_error` / `error` pair: `authorization_pending` is the normal answer.
pub async fn poll_admin_kiro_device_token<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    region: &str,
    client_id: &str,
    client_secret: &str,
    device_code: &str,
    proxy: Option<ProxySnapshot>,
) -> Result<Value, Response<Body>> {
    let region = aether_provider_transport::kiro::normalize_kiro_region(region);
    post_kiro_device_oidc_json(
        state,
        "kiro_device_poll",
        format!("https://oidc.{region}.amazonaws.com/token"),
        json!({
            "clientId": client_id,
            "clientSecret": client_secret,
            "grantType": "urn:ietf:params:oauth:grant-type:device_code",
            "deviceCode": device_code,
        }),
        proxy,
    )
    .await
}

/// The one POST behind the three Kiro IDC calls.
///
/// `endpoint_key` is both the token-URL override key and the request id: the `#[cfg(test)]`
/// override table is keyed by it, and the telemetry wants one name per operation.
async fn post_kiro_device_oidc_json<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    endpoint_key: &str,
    default_url: String,
    body: Value,
    proxy: Option<ProxySnapshot>,
) -> Result<Value, Response<Body>> {
    let url = state.provider_oauth_token_url(endpoint_key, &default_url);
    let host = Url::parse(&url)
        .ok()
        .and_then(|value| value.host_str().map(ToOwned::to_owned))
        .unwrap_or_default();
    let headers = http::HeaderMap::from_iter([
        (
            http::header::CONTENT_TYPE,
            http::header::HeaderValue::from_static("application/json"),
        ),
        (
            http::header::ACCEPT,
            http::header::HeaderValue::from_static("*/*"),
        ),
        (
            http::header::USER_AGENT,
            http::header::HeaderValue::from_static("node"),
        ),
        (
            http::header::HeaderName::from_static("x-amz-user-agent"),
            http::header::HeaderValue::from_static(KIRO_IDC_AMZ_USER_AGENT),
        ),
    ]);
    let headers = maybe_insert_host_header(headers, host.as_str());
    let response: ProviderOAuthHttpResponse = state
        .execute_provider_oauth_http_request(
            endpoint_key,
            http::Method::POST,
            &url,
            &headers,
            Some("application/json"),
            Some(body),
            None,
            proxy,
        )
        .await
        .map_err(|_| {
            build_internal_control_error_response(
                http::StatusCode::BAD_REQUEST,
                "发起设备授权失败: unknown",
            )
        })?;
    Ok(project_kiro_device_oidc_response(
        response.status,
        &response.body_text,
    ))
}

/// Project one upstream answer onto the closed Kiro IDC vocabulary.
///
/// An unparsable body, an unknown `error` or a successful status with a non-JSON body collapses to
/// `invalid_response` / `upstream_error`; the upstream's free text never survives.
pub fn project_kiro_device_oidc_response(status: http::StatusCode, body_text: &str) -> Value {
    match serde_json::from_str::<Value>(body_text) {
        Ok(payload) if status.is_success() => payload,
        Ok(payload) => json!({
            "_error": true,
            "error": kiro_device_oidc_error_code(&payload),
        }),
        Err(_) => json!({
            "_error": true,
            "error": if status.is_success() {
                "invalid_response"
            } else {
                "upstream_error"
            },
        }),
    }
}

/// The eleven OAuth error codes the Kiro IDC flows act on, and `upstream_error`.
fn kiro_device_oidc_error_code(payload: &Value) -> &'static str {
    let Some(error_code) = payload.get("error").and_then(Value::as_str).map(str::trim) else {
        return "upstream_error";
    };
    match error_code {
        "access_denied" => "access_denied",
        "authorization_pending" => "authorization_pending",
        "expired_token" => "expired_token",
        "invalid_client" => "invalid_client",
        "invalid_client_metadata" => "invalid_client_metadata",
        "invalid_grant" => "invalid_grant",
        "invalid_redirect_uri" => "invalid_redirect_uri",
        "invalid_request" => "invalid_request",
        "invalid_scope" => "invalid_scope",
        "slow_down" => "slow_down",
        "unauthorized_client" => "unauthorized_client",
        _ => "upstream_error",
    }
}

/// Set `Host` to the parsed URL's host, so a rewritten test URL still presents the
/// host the upstream's TLS/vhost expects.
fn maybe_insert_host_header(mut headers: http::HeaderMap, host: &str) -> http::HeaderMap {
    let host = host.trim();
    if host.is_empty() {
        return headers;
    }
    if let Ok(value) = http::HeaderValue::from_str(host) {
        headers.insert(http::header::HOST, value);
    }
    headers
}

#[cfg(test)]
fn read_admin_provider_oauth_decoder_with_limit(
    decoder: &mut impl std::io::Read,
    limit_bytes: usize,
) -> Option<Vec<u8>> {
    use std::io::Read;

    let read_limit = u64::try_from(limit_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut limited = decoder.take(read_limit);
    let mut out = Vec::new();
    limited.read_to_end(&mut out).ok()?;
    (out.len() <= limit_bytes).then_some(out)
}

#[cfg(test)]
mod response_decode_tests {
    use std::io::Cursor;

    use super::{project_kiro_device_oidc_response, read_admin_provider_oauth_decoder_with_limit};
    use axum::http::StatusCode;
    use serde_json::json;

    #[test]
    fn admin_oauth_decoder_accepts_exact_limit_and_rejects_limit_plus_one() {
        let mut exact = Cursor::new(vec![b'x'; 8]);
        assert_eq!(
            read_admin_provider_oauth_decoder_with_limit(&mut exact, 8),
            Some(vec![b'x'; 8])
        );

        let mut oversized = Cursor::new(vec![b'x'; 9]);
        assert!(read_admin_provider_oauth_decoder_with_limit(&mut oversized, 8).is_none());
    }

    #[test]
    fn kiro_oidc_error_projection_discards_upstream_free_text() {
        let known = project_kiro_device_oidc_response(
            StatusCode::BAD_REQUEST,
            r#"{
                "error": "authorization_pending",
                "error_description": "Bearer upstream-secret at https://internal.test"
            }"#,
        );
        assert_eq!(
            known,
            json!({"_error": true, "error": "authorization_pending"})
        );

        let unknown = project_kiro_device_oidc_response(
            StatusCode::BAD_REQUEST,
            r#"{
                "error": "Bearer-upstream-secret",
                "error_description": "https://user:password@internal.test"
            }"#,
        );
        assert_eq!(unknown, json!({"_error": true, "error": "upstream_error"}));

        let non_json = project_kiro_device_oidc_response(
            StatusCode::BAD_GATEWAY,
            "Bearer upstream-secret at https://internal.test",
        );
        assert_eq!(non_json, json!({"_error": true, "error": "upstream_error"}));

        let exposed = format!("{known}{unknown}{non_json}");
        for secret in ["upstream-secret", "password", "internal.test", "Bearer"] {
            assert!(!exposed.contains(secret));
        }
    }
}
