//! Public user surfaces: `/api/users/me` profile, API keys, sessions, usage,
//! preferences and referral views.
//!
//! The `users_me` route family: the profile and password writes, sessions, the
//! API-key CRUD with its provider, capability and routing-group sub-resources,
//! management tokens, usage views, endpoint status, preferences, model
//! capabilities, referrals and the client config. `GET /api/users/me` itself is the
//! auth crate's `handle_auth_me`, reused.
//!
//! Its only inbound edge is `support.rs` via
//! [`maybe_build_local_users_me_response`]; the host is a generic, and the
//! app-private view types are the `aether-data-contracts` rows with the same fields.

#![recursion_limit = "256"]

mod api_error;
pub mod api_key_routing;
mod api_keys;
mod capabilities;
mod catalog;
pub mod host;
mod management_tokens;
pub mod model_sanitize;
mod preferences;
mod profile;
mod referral;
mod routes;
mod routing_groups;
mod sessions;
mod shared;
mod usage;

pub use self::api_error::ApiError;
pub use self::host::PublicUsersHost;
pub use self::routes::maybe_build_local_users_me_response;
