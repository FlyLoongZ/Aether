//! Public auth surfaces: login, registration, email verification, sessions,
//! LDAP, per-identity rate limits and refresh-cookie policy.
//!
//! `apps/aether-gateway/src/handlers/public/support/{auth,auth_helpers,auth_email,
//! auth_ldap,auth_rate_limit,auth_registration,auth_session,auth_turnstile,
//! auth_cookie_policy,base_url}.rs` and `support/auth/dispatch.rs` moved out of
//! the binary whole — every function body is the app's, byte for byte, with two
//! kinds of change:
//!
//! - the error type is [`aether_contracts::ContractError`] instead of the app's
//!   `GatewayError`, narrowed once at the app's host impl;
//! - the host is a generic (`state: &H where H: PublicAuthHost`)
//!   instead of `&AppState`, so every existing app call site keeps its spelling.
//!
//! # What this family is
//!
//! The ten `/api/auth/**` route kinds plus the two payload builders the
//! registration and login forms read, and the vocabulary four other public
//! families depend on: the error body
//! ([`build_auth_error_response`]), the cookie helpers, the bearer-token guard
//! ([`auth_session::resolve_authenticated_local_user`]) and the "unhandled auth
//! route" 501.
//!
//! # What stayed in the app
//!
//! * [`PublicAuthHost`]'s implementation: `support/auth/host.rs`, the single
//!   place that says "this process is the public auth host".
//! * `local_auth_token.rs`. Not because it carries state — it carries none — but
//!   because it resolves its own secret with a `#[cfg(test)]` fallback that only
//!   holds for the crate being compiled. Mirroring the code here (see
//!   [`crate::token`]) and taking the secret from
//!   [`PublicAuthHost::jwt_secret`] is what keeps the app's token test suite
//!   green.
//! * `support/oauth.rs`, which is 33 reaches into `crate::oauth::*` and eight
//!   `aether_oauth::gateway::*` port impls named on `&AppState`; it uses
//!   [`auth_session::build_auth_login_success_response`] and
//!   [`auth_session::resolve_authenticated_local_user`] from here.
//! * The two tests that need `AppState::new()`: the unhandled-auth-route 501 and
//!   the concurrent email-challenge consumption. Both seed the app's in-memory
//!   stores or a real runtime-state backend.
//!
//! # The three files that had to change shape before the move
//!
//! Three call sites touched `AppState` fields a generic host does not have, so
//! the port had to exist first or the crate would not compile at all:
//! `auth_email.rs` read `_state.auth_email_delivery_store` directly,
//! `auth_turnstile.rs` read `turnstile_siteverify_url_override` and
//! `turnstile_siteverify_timeout_override`, and every token/rate-limit/email-key
//! site reached the JWT secret through `local_auth_token`. They are now
//! [`PublicAuthHost::record_auth_email_delivery`], the two override accessors and
//! [`PublicAuthHost::jwt_secret`].

#![recursion_limit = "256"]

mod api_error;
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
pub mod referrals;
pub mod token;

pub use self::api_error::ApiError;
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
