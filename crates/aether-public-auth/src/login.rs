//! `POST /api/auth/login`: the local and LDAP branches, and the dummy-hash
//! timing guard that keeps "no such user" indistinguishable from "wrong password".
//!
//! [`build_auth_internal_error_response`] is the login family's 500: it logs the
//! event name and answers a fixed sentence, never the error. Registration has its
//! own variant because there the sentence comes from the caller.

use aether_gateway_control::{GatewayControlDecision, PublicRequestContext};
use axum::body::Body;
use axum::http::{self, Response};
use serde::Deserialize;

use crate::auth_helpers::{
    auth_now, build_auth_error_response, extract_client_device_id_header,
    normalize_auth_login_identifier, validate_auth_login_password,
};
use crate::auth_ldap::{authenticate_auth_ldap_user, local_password_login_allowed_for_user};
use crate::auth_rate_limit::{
    enforce_auth_identity_rate_limit, enforce_auth_ip_rate_limit, AUTH_LOGIN_RATE_LIMIT,
};
use crate::auth_session::build_auth_login_success_response;
use crate::host::PublicAuthHost;

const AUTH_DUMMY_PASSWORD_HASH: &str =
    "$2y$10$.OBQfixAECpsb8V/VS3csOMf00x2E/jD/gnud20t6RG0yiQosyOZ2";

#[derive(Deserialize)]
struct AuthLoginRequest {
    email: String,
    password: String,
    #[serde(default = "default_auth_login_type")]
    auth_type: String,
}

fn default_auth_login_type() -> String {
    "local".to_string()
}

/// A config value as `f64`, defaulting on a missing or unparseable one.
pub(crate) fn system_config_f64(value: Option<&serde_json::Value>, default: f64) -> f64 {
    match value {
        Some(serde_json::Value::Number(value)) => value.as_f64().unwrap_or(default),
        Some(serde_json::Value::String(value)) => value.trim().parse::<f64>().unwrap_or(default),
        _ => default,
    }
}

/// A config value as a lower-cased, non-empty string list.
///
/// Accepts a JSON array or a comma-separated string, because the settings UI
/// writes either.
pub(crate) fn system_config_string_list(value: Option<&serde_json::Value>) -> Vec<String> {
    match value {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_ascii_lowercase())
            .collect(),
        Some(serde_json::Value::String(value)) => value
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_ascii_lowercase())
            .collect(),
        _ => Vec::new(),
    }
}

/// A 500 for the login family, with a fixed public sentence.
///
/// The error itself is never rendered: `event_name` is the whole diagnostic, and
/// the callers already route the interesting ones through the redactor.
pub fn build_auth_internal_error_response(
    event_name: &'static str,
    _error: impl std::fmt::Debug,
    clear_cookie: bool,
) -> Response<Body> {
    tracing::error!(event_name = event_name, "authentication operation failed");
    build_auth_error_response(
        http::StatusCode::INTERNAL_SERVER_ERROR,
        "认证服务暂不可用，请稍后重试",
        clear_cookie,
    )
}

async fn verify_auth_password(
    password: &str,
    password_hash: &str,
) -> Result<bool, tokio::task::JoinError> {
    let password = password.to_string();
    let password_hash = password_hash.to_string();
    tokio::task::spawn_blocking(move || bcrypt::verify(password, &password_hash).unwrap_or(false))
        .await
}

/// `POST /api/auth/login`.
pub async fn handle_auth_login<H>(
    state: &H,
    _request_contextt: &PublicRequestContext<GatewayControlDecision>,
    headers: &http::HeaderMap,
    client_ip: std::net::IpAddr,
    request_body: Option<&axum::body::Bytes>,
) -> Response<Body>
where
    H: PublicAuthHost,
{
    if let Err(response) = enforce_auth_ip_rate_limit(state, AUTH_LOGIN_RATE_LIMIT, client_ip).await
    {
        return response.into();
    }
    let Some(request_body) = request_body else {
        return build_auth_error_response(http::StatusCode::BAD_REQUEST, "缺少登录请求体", false);
    };
    let payload = match serde_json::from_slice::<AuthLoginRequest>(request_body) {
        Ok(value) => value,
        Err(_) => {
            return build_auth_error_response(
                http::StatusCode::BAD_REQUEST,
                "无效的登录请求",
                false,
            )
        }
    };
    let identifier = normalize_auth_login_identifier(&payload.email);
    if identifier.is_empty() {
        return build_auth_error_response(
            http::StatusCode::BAD_REQUEST,
            "邮箱或用户名不能为空",
            false,
        );
    }
    if let Err(response) =
        enforce_auth_identity_rate_limit(state, AUTH_LOGIN_RATE_LIMIT, &identifier).await
    {
        return response.into();
    }
    if let Err(detail) = validate_auth_login_password(&payload.password) {
        return build_auth_error_response(http::StatusCode::BAD_REQUEST, detail, false);
    }
    // Login creates a cookie-backed session. Requiring a custom header prevents
    // cross-site forms from logging a victim's browser into an attacker's account.
    let client_device_id = match extract_client_device_id_header(headers) {
        Ok(value) => value,
        Err(response) => return response.into(),
    };
    let auth_type = payload.auth_type.trim().to_ascii_lowercase();
    let (user, expected_password_hash) = match auth_type.as_str() {
        "local" => {
            let user = match state.find_user_auth_by_identifier(&identifier).await {
                Ok(user) => user,
                Err(err) => {
                    return build_auth_internal_error_response(
                        "auth_login_user_lookup_failed",
                        err,
                        false,
                    )
                }
            };
            let basic_user_is_eligible = user.as_ref().is_some_and(|user| {
                !user.is_deleted
                    && user.is_active
                    && user.auth_source.eq_ignore_ascii_case("local")
                    && user
                        .password_hash
                        .as_deref()
                        .is_some_and(|hash| !hash.is_empty())
            });
            let local_login_is_allowed =
                match local_password_login_allowed_for_user(state, user.as_ref()).await {
                    Ok(allowed) => allowed,
                    Err(err) => {
                        return build_auth_internal_error_response(
                            "auth_login_settings_lookup_failed",
                            err,
                            false,
                        )
                    }
                };
            let user_is_eligible = basic_user_is_eligible && local_login_is_allowed;
            let password_hash = user
                .as_ref()
                .filter(|_| user_is_eligible)
                .and_then(|user| user.password_hash.as_deref())
                .unwrap_or(AUTH_DUMMY_PASSWORD_HASH)
                .to_string();
            let password_matches =
                match verify_auth_password(&payload.password, &password_hash).await {
                    Ok(matches) => matches,
                    Err(err) => {
                        return build_auth_internal_error_response(
                            "auth_login_password_worker_failed",
                            err,
                            false,
                        )
                    }
                };
            if !user_is_eligible || !password_matches {
                return build_auth_error_response(
                    http::StatusCode::UNAUTHORIZED,
                    "邮箱或密码错误",
                    false,
                );
            }
            (
                user.expect("eligible authenticated local user should exist"),
                Some(password_hash),
            )
        }
        "ldap" => {
            let ldap_user = match authenticate_auth_ldap_user(state, &identifier, &payload.password)
                .await
            {
                Ok(Some(user)) => user,
                Ok(None) => {
                    return build_auth_error_response(
                        http::StatusCode::UNAUTHORIZED,
                        "邮箱或密码错误",
                        false,
                    )
                }
                Err(err) => {
                    return build_auth_internal_error_response("auth_ldap_login_failed", err, false)
                }
            };
            let _ = &ldap_user.display_name;
            let initial_gift = match state
                .read_system_config_json_value("default_user_initial_gift_usd")
                .await
            {
                Ok(value) => system_config_f64(value.as_ref(), 10.0),
                Err(err) => {
                    return build_auth_internal_error_response(
                        "auth_ldap_settings_lookup_failed",
                        err,
                        false,
                    )
                }
            };
            let user = match state
                .get_or_create_ldap_auth_user(
                    ldap_user.email,
                    ldap_user.username,
                    Some(ldap_user.ldap_dn),
                    Some(ldap_user.ldap_username),
                    auth_now(),
                    initial_gift,
                    false,
                )
                .await
            {
                Ok(Some(user)) => user,
                Ok(None) => {
                    return build_auth_error_response(
                        http::StatusCode::UNAUTHORIZED,
                        "邮箱或密码错误",
                        false,
                    )
                }
                Err(err) => {
                    return build_auth_internal_error_response(
                        "auth_ldap_user_sync_failed",
                        err,
                        false,
                    )
                }
            };
            (user, None)
        }
        _ => {
            return build_auth_error_response(
                http::StatusCode::BAD_REQUEST,
                "不支持的认证类型",
                false,
            )
        }
    };

    build_auth_login_success_response(
        state,
        headers,
        client_ip,
        client_device_id,
        user,
        expected_password_hash.as_deref(),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::{
        build_auth_internal_error_response, verify_auth_password, AUTH_DUMMY_PASSWORD_HASH,
    };
    use axum::body::to_bytes;
    use axum::http::StatusCode;

    #[tokio::test]
    async fn auth_dummy_password_hash_has_fixed_bcrypt_work() {
        assert!(verify_auth_password("secret123", AUTH_DUMMY_PASSWORD_HASH)
            .await
            .expect("password worker should complete"));
        assert!(
            !verify_auth_password("incorrect-password", AUTH_DUMMY_PASSWORD_HASH)
                .await
                .expect("password worker should complete")
        );
    }

    #[tokio::test]
    async fn auth_internal_error_response_does_not_expose_error_detail() {
        let response = build_auth_internal_error_response(
            "auth_internal_error_response_test",
            "database secret diagnostic",
            false,
        );
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body should read");
        let payload: serde_json::Value =
            serde_json::from_slice(&body).expect("json body should parse");
        assert_eq!(payload["detail"], "服务暂不可用，请稍后重试");
        assert!(!String::from_utf8_lossy(&body).contains("database secret diagnostic"));
    }
}
