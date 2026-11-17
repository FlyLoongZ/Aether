//! Gateway-side OAuth code that needs host facts the crate cannot name.
//!
//! Four concerns live here:
//!
//! * [`state_store`]: the single-use nonce records carried between the authorize redirect and
//!   the provider callback;
//! * [`proxy`]: the proxy snapshot an OAuth network context must use;
//! * [`http_executor`]: the production [`crate::network::OAuthHttpExecutor`], which either
//!   connects directly (identity OAuth) or hands the plan to the host execution runtime
//!   (provider account operations);
//! * [`identity_repo`] / [`identity_ports`]: the identity account flows.
//!
//! All of them need facts only the gateway owns (runtime KV, the runtime secret envelope, the
//! proxy node table, the execution runtime, the user repository). Those are declared as the
//! narrow ports in [`ports`]; the gateway implements them for `AppState` / `AdminAppState`,
//! and the logic here stays testable with a stub host.

pub mod endpoint;
pub mod execution_limits;
pub mod http_executor;
pub mod identity_ports;
pub mod identity_repo;
pub mod ports;
pub mod proxy;
pub mod state_store;

pub use aether_contracts::unavailable_proxy_snapshot;
pub use endpoint::{
    build_pinned_identity_oauth_client, collect_identity_oauth_response_body,
    parse_identity_oauth_endpoint, resolve_identity_oauth_endpoint,
    validate_identity_oauth_resolved_addrs, IdentityOAuthEndpointPolicy,
    ResolvedIdentityOAuthEndpoint,
};
pub use execution_limits::{
    decode_base64_body_with_limit, maximum_base64_len_for_decoded_limit,
    with_upstream_response_body_limit, EXECUTION_RESPONSE_BODY_LIMIT_HEADER,
};
pub use http_executor::{
    contract_error_to_oauth_error, execution_result_to_oauth_response,
    identity_oauth_endpoint_policy, oauth_execution_plan, GatewayOAuthHttpExecutor,
};
pub use identity_ports::{
    IdentityOAuthHost, IdentityOAuthProviderSource, IdentityOAuthUserRepository,
    IdentityOAuthWalletProvisioner, SystemConfigJsonSource,
};
pub use identity_repo::{
    bind_identity_oauth_to_user, get_enabled_identity_oauth_provider_config,
    list_bindable_identity_oauth_providers, list_enabled_identity_oauth_providers,
    list_identity_oauth_links, lock_identity_oauth_mutation, resolve_identity_oauth_login_user,
    unbind_identity_oauth, IdentityOAuthAccountError, IdentityOAuthLinkSummary,
    IdentityOAuthProviderSummary,
};
pub use ports::{ExecutionRuntimeHost, OAuthProxyResolver, OAuthStateKv, OAuthStateSecretSealer};
pub use proxy::{
    resolve_identity_oauth_network_context, resolve_provider_oauth_operation_proxy_snapshot,
};
pub use state_store::{
    consume_identity_oauth_state, decode_identity_oauth_state, identity_oauth_state_secret_purpose,
    identity_oauth_state_storage_key, is_generated_oauth_nonce, is_lower_hex_sha256,
    load_identity_oauth_state, save_identity_oauth_state, validate_identity_oauth_state,
    IdentityOAuthStateMode, StoredIdentityOAuthState, IDENTITY_OAUTH_STATE_SECRET_PURPOSE,
};
