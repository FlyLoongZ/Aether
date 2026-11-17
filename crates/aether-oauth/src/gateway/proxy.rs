//! Proxy resolution for OAuth network contexts.
//!
//! Moved out of `apps/aether-gateway/src/oauth/proxy.rs`. Everything here used
//! to reach into `AppState` (and, for admin provider operations, into
//! `AdminAppState`); the two entry points now take [`OAuthProxyResolver`] so the
//! decision logic lives in the crate while the lookup stays in the gateway.

use aether_contracts::unavailable_proxy_snapshot;
use aether_contracts::ProxySnapshot;
use serde_json::Value;

use crate::network::{NetworkRequirement, OAuthNetworkContext, OAuthNetworkPolicy, OAuthTimeouts};

use super::ports::OAuthProxyResolver;

/// Network context for an identity OAuth login/bind request.
///
/// Identity flows only ever follow the system proxy: the same request must work
/// on deployments that have no proxy at all.
pub async fn resolve_identity_oauth_network_context(
    state: &(impl OAuthProxyResolver + ?Sized),
) -> OAuthNetworkContext {
    let proxy = state.resolve_system_proxy_snapshot().await;
    OAuthNetworkContext {
        policy: OAuthNetworkPolicy::DirectOrSystemProxy,
        requirement: NetworkRequirement::Optional,
        timeouts: if proxy.is_some() {
            OAuthTimeouts::PROXY_DEFAULT
        } else {
            OAuthTimeouts::DIRECT_DEFAULT
        },
        proxy,
    }
}

/// Proxy snapshot for an admin provider OAuth operation.
///
/// Precedence: an explicit temporary node id (an operator picked it for this one
/// operation), then the first configured proxy that resolves, then the system
/// proxy.
pub async fn resolve_provider_oauth_operation_proxy_snapshot(
    state: &(impl OAuthProxyResolver + ?Sized),
    temporary_proxy_node_id: Option<&str>,
    configured_proxies: &[Option<&Value>],
) -> Option<ProxySnapshot> {
    if let Some(temporary_proxy_node_id) = temporary_proxy_node_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return state
            .resolve_proxy_node_snapshot(Some(temporary_proxy_node_id))
            .await
            .or_else(|| {
                Some(unavailable_proxy_snapshot(
                    "temporary_proxy_node_unavailable",
                ))
            });
    }

    for proxy in configured_proxies {
        if let Some(snapshot) = state.resolve_configured_proxy_snapshot(*proxy).await {
            return Some(snapshot);
        }
    }
    state.resolve_system_proxy_snapshot().await
}
