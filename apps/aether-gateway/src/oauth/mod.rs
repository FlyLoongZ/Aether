mod gateway_ports;
mod http_executor;
mod proxy;
mod state_store;

pub(crate) use gateway_ports::{
    bind_identity_oauth_to_user, get_enabled_identity_oauth_provider_config,
    list_bindable_identity_oauth_providers, list_enabled_identity_oauth_providers,
    list_identity_oauth_links, resolve_identity_oauth_login_user, unbind_identity_oauth,
};
pub(crate) use http_executor::GatewayOAuthHttpExecutor;
// The account error and the mutation lock are pure crate-side items: no host
// state is involved, so they are re-exported rather than wrapped.
pub(crate) use aether_oauth::gateway::{lock_identity_oauth_mutation, IdentityOAuthAccountError};
pub(crate) use proxy::{
    resolve_identity_oauth_network_context, resolve_provider_oauth_operation_proxy_snapshot,
};
#[cfg(test)]
pub(crate) use state_store::identity_oauth_state_storage_key;
pub(crate) use state_store::{
    consume_identity_oauth_state, load_identity_oauth_state, save_identity_oauth_state,
    IdentityOAuthStateMode, StoredIdentityOAuthState,
};
