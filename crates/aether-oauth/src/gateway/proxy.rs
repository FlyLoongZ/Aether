//! Proxy resolution for OAuth network contexts.
//!
//! Moved out of `apps/aether-gateway/src/oauth/proxy.rs`. Everything here used
//! to reach into `AppState` (and, for admin provider operations, into
//! `AdminAppState`); the two entry points now take [`OAuthProxyResolver`] so the
//! decision logic lives in the crate while the lookup stays in the gateway.

use aether_contracts::ProxySnapshot;
use serde_json::{Map, Value};

use crate::network::{NetworkRequirement, OAuthNetworkContext, OAuthNetworkPolicy, OAuthTimeouts};

use super::ports::OAuthProxyResolver;

const PROXY_UNAVAILABLE_REASON_EXTRA_KEY: &str = "aether_proxy_unavailable_reason";

/// A snapshot that reports why no usable proxy could be resolved.
///
/// The `reason` string is part of the diagnostic contract downstream (admin UI,
/// logs), so the extra key is repeated here verbatim from the gateway's
/// `state::proxy::unavailable_proxy_snapshot`. Keeping one copy would mean the
/// gateway depending on the crate for a pure constructor — that dedup belongs in
/// the caller, not here.
pub fn unavailable_proxy_snapshot(reason: &str) -> ProxySnapshot {
    let extra = Map::from_iter([(
        PROXY_UNAVAILABLE_REASON_EXTRA_KEY.to_string(),
        Value::String(reason.to_string()),
    )]);
    ProxySnapshot {
        enabled: Some(true),
        mode: Some("unavailable".to_string()),
        node_id: None,
        label: None,
        url: None,
        extra: Some(Value::Object(extra)),
    }
}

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
