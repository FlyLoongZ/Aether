//! Public auth surfaces: login, registration, email verification, sessions,
//! LDAP, per-identity rate limits, refresh-cookie policy and OAuth identity.
//!
//! The `/api/auth/**` route kinds, the payload builders the login and
//! registration forms read, the vocabulary four other public families use, and
//! the `/api/oauth/**` kinds, because OAuth login finishes by minting the same
//! refresh cookie.
//! Errors are [`aether_contracts::ContractError`], narrowed once at the app's
//! host impl; the host is a generic, so existing call sites keep their spelling.
//! [`crate::token`] mirrors `local_auth_token.rs`, whose `#[cfg(test)]` secret
//! fallback only holds for the compiled crate, and takes the secret from
//! [`PublicAuthHost::jwt_secret`].

#![recursion_limit = "256"]

/// 旧的 crate 内路径 `crate::api_error::ApiError`；类型已统一到 [`aether_admin_api::ApiError`]。
mod api_error {
    pub use aether_admin_api::ApiError;
}

pub mod auth_cookie_policy;
pub mod auth_email;
pub mod auth_helpers;
pub mod auth_ldap;
pub mod auth_rate_limit;
pub mod auth_registration;
pub mod auth_session;
pub mod auth_turnstile;
pub mod base_url;
pub mod dispatch;
pub mod host;
mod login;
pub mod oauth;
pub mod registration_support;
pub mod token;

pub use self::auth_email::{auth_email_is_verified, consume_auth_email_registration_proof};
pub use self::auth_helpers::{
    auth_refresh_cookie_name, auth_refresh_cookie_secure, build_auth_error_response,
    build_auth_error_response_with_code, build_auth_json_response,
    build_auth_refresh_cookie_clear_header, build_auth_registration_settings_payload,
    build_auth_settings_payload, extract_client_device_id, extract_cookie_value,
    mark_sensitive_response_no_store, AuthErrorCode,
};
pub use self::auth_ldap::{local_password_login_allowed_for_user, AuthLdapAuthenticatedUser};
pub use self::auth_rate_limit::enforce_admin_auth_ip_rate_limit;
pub use self::auth_registration::{auth_password_policy_level, validate_auth_register_password};
pub use self::auth_session::{build_auth_login_success_response, handle_auth_me};
pub use self::base_url::base_url_from_request;
pub use self::dispatch::maybe_build_local_auth_response;
pub use self::host::PublicAuthHost;
pub use self::login::handle_auth_login;
pub use self::oauth::{maybe_build_local_oauth_response, PublicOAuthHost};
pub use aether_admin_api::ApiError;
