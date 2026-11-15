//! App-side implementations of the `aether-oauth` gateway ports.
//!
//! `aether_oauth::gateway` cannot name `AppState` or `AdminAppState` (the app
//! depends on the crate, never the other way round), so the identity OAuth state
//! store and the proxy resolver are parameterised by the narrow traits declared
//! in `aether_oauth::gateway::ports`. This file is the single place where those
//! traits meet the gateway.
//!
//! Every fallible method maps `GatewayError` onto `aether_contracts::ContractError`
//! with `GatewayError::into_contract_error()`. The reverse conversion lives in
//! `crate::error` as `impl From<ContractError> for GatewayError`; the orphan rule
//! forbids the `From<GatewayError> for ContractError` direction, and adding it
//! would drag the crate back into depending on the app.
//!
//! NOTE: `aether_oauth::gateway::state_store` accepts `impl OAuthStateKv +
//! OAuthStateSecretSealer` and `aether_oauth::gateway::proxy` accepts
//! `impl OAuthProxyResolver`, so no blanket impls or `Box<dyn _>` are needed.

use aether_contracts::{ContractError, ProxySnapshot};
use aether_oauth::gateway::{OAuthProxyResolver, OAuthStateKv, OAuthStateSecretSealer};
use async_trait::async_trait;
use serde_json::Value;

use crate::admin_api::AdminAppState;
use crate::handlers::shared::{open_runtime_secret_payload, seal_runtime_secret_payload};
use crate::{AppState, GatewayError};

/// Runtime KV used to hold the pending identity OAuth state.
///
/// The delegate is `AppState::runtime_kv_setex` / `runtime_kv_get` /
/// `runtime_kv_getdel`, i.e. the `RuntimeState` backend (memory or Redis)
/// directly — not the data layer — because the record is a 10-minute cache
/// entry, not durable state.
#[async_trait]
impl OAuthStateKv for AppState {
    async fn kv_get(&self, key: &str) -> Result<Option<String>, ContractError> {
        AppState::runtime_kv_get(self, key)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn kv_getdel(&self, key: &str) -> Result<Option<String>, ContractError> {
        AppState::runtime_kv_getdel(self, key)
            .await
            .map_err(GatewayError::into_contract_error)
    }

    async fn kv_setex(
        &self,
        key: &str,
        value: &str,
        ttl_seconds: u64,
    ) -> Result<(), ContractError> {
        AppState::runtime_kv_setex(self, key, value, ttl_seconds)
            .await
            .map_err(GatewayError::into_contract_error)
    }
}

/// Runtime secret envelope used to seal the stored state.
///
/// `open_runtime_secret_payload` already tries the current root key and then the
/// previous one, which is what the state store relies on for a rolling key
/// rotation; it also logs failures with the purpose family only.
impl OAuthStateSecretSealer for AppState {
    fn seal_secret(&self, purpose: &str, plaintext: &str) -> Option<String> {
        seal_runtime_secret_payload(self, purpose, plaintext)
    }

    fn open_secret(&self, purpose: &str, stored: &str) -> Option<String> {
        open_runtime_secret_payload(self, purpose, stored)
    }
}

/// System proxy only — enough for identity OAuth login/bind redirects.
#[async_trait]
impl OAuthProxyResolver for AppState {
    async fn resolve_system_proxy_snapshot(&self) -> Option<ProxySnapshot> {
        AppState::resolve_system_proxy_snapshot(self).await
    }

    async fn resolve_configured_proxy_snapshot(
        &self,
        raw: Option<&Value>,
    ) -> Option<ProxySnapshot> {
        AppState::resolve_configured_proxy_snapshot(self, raw).await
    }

    async fn resolve_proxy_node_snapshot(&self, node_id: Option<&str>) -> Option<ProxySnapshot> {
        AppState::resolve_proxy_node_snapshot(self, node_id).await
    }
}

/// Admin provider OAuth operations additionally resolve a temporary proxy node
/// picked for this single operation; that lookup lives on `AdminAppState`.
#[async_trait]
impl OAuthProxyResolver for AdminAppState<'_> {
    async fn resolve_system_proxy_snapshot(&self) -> Option<ProxySnapshot> {
        self.app().resolve_system_proxy_snapshot().await
    }

    async fn resolve_configured_proxy_snapshot(
        &self,
        raw: Option<&Value>,
    ) -> Option<ProxySnapshot> {
        self.app().resolve_configured_proxy_snapshot(raw).await
    }

    async fn resolve_proxy_node_snapshot(&self, node_id: Option<&str>) -> Option<ProxySnapshot> {
        self.resolve_admin_proxy_node_snapshot(node_id).await
    }
}
