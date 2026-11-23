//! The OAuth protocol step: template → authorization URL → token payload.
//!
//! Nothing here reads a catalogue row, and nothing takes a host except the three exchange
//! functions, which need the process's OAuth transport and therefore its execution pipeline.
//!
//! [`template`] maps fixed provider types to an admin OAuth template; [`storage`] builds the
//! `start` payload; [`exchange`] turns a code, a refresh token or a Claude `session_key` into a
//! token payload; [`auth_config`] re-exports the provider-specific `auth_config` enrichment.
//!
//! The last `use` re-exports `aether-domain-values`' host-free provider-state helpers (nonce and
//! PKCE generators, the unverified-JWT reader, the JSON coercions, the Kiro device defaults, the
//! callback-URL parser), so the call sites in `dispatch/` keep one spelling.

mod auth_config;
mod exchange;
mod storage;
mod template;

pub use self::auth_config::enrich_admin_provider_oauth_auth_config;
pub use self::exchange::{
    authorize_admin_provider_oauth_with_cookie, exchange_admin_provider_oauth_code,
    exchange_admin_provider_oauth_refresh_token,
};
pub use self::storage::build_provider_oauth_start_response;
pub use self::template::{
    admin_provider_oauth_template, build_admin_provider_oauth_backend_unavailable_response,
    build_admin_provider_oauth_supported_types_payload, is_fixed_provider_type_for_provider_oauth,
};
pub use aether_domain_values::provider::state::{
    build_kiro_device_key_name, current_unix_secs, decode_jwt_claims, default_kiro_device_region,
    default_kiro_device_start_url, generate_provider_oauth_nonce,
    generate_provider_oauth_pkce_verifier, json_non_empty_string, json_u64_value,
    normalize_kiro_device_region, parse_provider_oauth_callback_params, provider_oauth_pkce_s256,
};
