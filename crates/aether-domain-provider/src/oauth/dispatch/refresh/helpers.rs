use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_provider_transport::GatewayProviderTransportSnapshot as AdminGatewayProviderTransportSnapshot;
use axum::{body::Body, response::Response};
use serde_json::{Map, Value};

pub(super) enum RefreshDispatch<T> {
    Continue(T),
    Respond(Response<Body>),
}

pub(super) struct RefreshRequestContext {
    pub(super) key_id: String,
    pub(super) key: StoredProviderCatalogKey,
    pub(super) provider: StoredProviderCatalogProvider,
    pub(super) provider_type: String,
    pub(super) trace_id: String,
    pub(super) transport: AdminGatewayProviderTransportSnapshot,
}

pub(super) struct RefreshSuccessContext {
    pub(super) provider_type: String,
    pub(super) refreshed_auth_config: Map<String, Value>,
    pub(super) refreshed_expires_at_unix_secs: Option<u64>,
    pub(super) account_state_recheck_attempted: bool,
    pub(super) account_state_recheck_error: Option<String>,
}

pub(super) fn decrypt_auth_config<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key: &StoredProviderCatalogKey,
) -> Option<String> {
    crate::write::credentials::open_key_auth_config(state.provider_ops_secret_key_ring(), key)
        .ok()
        .flatten()
}

pub(super) fn parse_auth_config_object(plaintext: &str) -> Map<String, Value> {
    serde_json::from_str::<Value>(plaintext)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

pub(super) fn refreshed_auth_config_object<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key: &StoredProviderCatalogKey,
) -> Map<String, Value> {
    decrypt_auth_config(state, key)
        .map(|plaintext| parse_auth_config_object(&plaintext))
        .unwrap_or_default()
}

pub(super) fn auth_config_has_refresh_token(auth_config: &Map<String, Value>) -> bool {
    auth_config
        .get("refresh_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .is_some_and(|value| !value.is_empty())
}
