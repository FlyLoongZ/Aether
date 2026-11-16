//! Ten one-line forwards to `aether-provider-transport`, and the connector-proxy
//! resolver that uses two of them.
//!
//! # Why this file did not move in wave 6
//!
//! It is the one file of `handlers/admin/request/provider/**` that is not a
//! handler. Every method here is either a leaf lookup in
//! `aether-provider-transport` (`fixed_provider_template`,
//! `resolve_transport_profile`, `apply_local_header_rules`, …) or a call into
//! this process's own proxy resolver, and the callers are **not** in the provider
//! family:
//!
//! * `handlers/admin/features/gemini_files/upload/stage.rs` — seven of them;
//! * `handlers/admin/model/external_cache.rs` — `resolve_admin_proxy_node_snapshot`;
//! * `maintenance/runtime/fixed_provider_reconciliation.rs` and
//!   `maintenance/runtime/pool_quota_probe.rs` — `fixed_provider_template`.
//!
//! They call them on an `AppState`/`AdminAppState` handle, so the methods have to
//! be inherent on `AppState` (a crate cannot add an inherent method to a foreign
//! type), and turning ten pure lookups into `ProviderHost` capabilities would be
//! exactly the "a port with one pure implementation is not a port" mistake the
//! earlier waves kept removing. Wave 6 may not edit any of those three callers,
//! so the file stays where it is, with its tests, until they can name
//! `aether_provider_transport` directly.
//!
//! `resolve_admin_connector_proxy_snapshot` is the one method here that is also a
//! `ProviderHost` capability (`impl ProviderHost for AppState` forwards to it).
//! Its body belongs to this process — the proxy-node catalogue, the password
//! envelope and the `unavailable` snapshot vocabulary are all `state/proxy.rs`'s —
//! so it stays here too.

use crate::AppState;
use aether_contracts::ProxySnapshot;
use aether_provider_transport::GatewayProviderTransportSnapshot as AdminGatewayProviderTransportSnapshot;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use url::Url;

/// Admin-handler methods `Deref` puts within reach of `AdminAppState<'_>`.
impl AppState {
    pub(crate) fn fixed_provider_template(
        &self,
        provider_type: &str,
    ) -> Option<&'static crate::provider_transport::provider_types::FixedProviderTemplate> {
        crate::provider_transport::provider_types::fixed_provider_template(provider_type)
    }

    pub(crate) async fn resolve_admin_connector_proxy_snapshot(
        &self,
        connector_config: Option<&Map<String, Value>>,
    ) -> Option<ProxySnapshot> {
        let explicit_node_id_value =
            connector_config.and_then(|config| config.get("proxy_node_id"));
        if explicit_node_id_value.is_some_and(|value| !value.is_null()) {
            let explicit_node_id = connector_config
                .and_then(|config| admin_provider_transport_string_field(config, "proxy_node_id"));
            return self
                .resolve_admin_proxy_node_snapshot(explicit_node_id.as_deref())
                .await
                .or_else(|| {
                    Some(crate::state::unavailable_proxy_snapshot(
                        "admin_connector_proxy_node_unavailable",
                    ))
                });
        }

        if let Some(raw_proxy) = connector_config.and_then(|config| config.get("proxy")) {
            if let Some(proxy) = admin_provider_transport_proxy_snapshot(raw_proxy) {
                return Some(proxy);
            }
        }

        self.resolve_system_proxy_snapshot().await
    }

    pub(crate) async fn resolve_admin_proxy_node_snapshot(
        &self,
        node_id: Option<&str>,
    ) -> Option<ProxySnapshot> {
        self.resolve_proxy_node_snapshot(node_id).await
    }

    pub(crate) fn supports_local_gemini_transport_with_network(
        &self,
        transport: &AdminGatewayProviderTransportSnapshot,
        api_format: &str,
    ) -> bool {
        crate::provider_transport::policy::supports_local_gemini_transport_with_network(
            transport, api_format,
        )
    }

    pub(crate) fn resolve_local_gemini_auth(
        &self,
        transport: &AdminGatewayProviderTransportSnapshot,
    ) -> Option<(String, String)> {
        crate::provider_transport::auth::resolve_local_gemini_auth(transport)
    }

    pub(crate) fn build_passthrough_headers_with_auth(
        &self,
        headers: &axum::http::HeaderMap,
        auth_header: &str,
        auth_value: &str,
        extra_headers: &BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        crate::provider_transport::auth::build_passthrough_headers_with_auth(
            headers,
            auth_header,
            auth_value,
            extra_headers,
        )
    }

    pub(crate) fn apply_local_header_rules(
        &self,
        headers: &mut BTreeMap<String, String>,
        rules: Option<&serde_json::Value>,
        protected_keys: &[&str],
        body: &serde_json::Value,
        original_body: Option<&serde_json::Value>,
    ) -> bool {
        crate::provider_transport::apply_local_header_rules(
            headers,
            rules,
            protected_keys,
            body,
            original_body,
        )
    }

    pub(crate) fn build_gemini_files_passthrough_url(
        &self,
        upstream_base_url: &str,
        path: &str,
        query: Option<&str>,
    ) -> Option<String> {
        crate::provider_transport::url::build_gemini_files_passthrough_url(
            upstream_base_url,
            path,
            query,
        )
    }

    pub(crate) fn resolve_transport_profile(
        &self,
        transport: &AdminGatewayProviderTransportSnapshot,
    ) -> Option<aether_contracts::ResolvedTransportProfile> {
        crate::provider_transport::resolve_transport_profile(transport)
    }

    pub(crate) fn resolve_transport_execution_timeouts(
        &self,
        transport: &AdminGatewayProviderTransportSnapshot,
    ) -> Option<aether_contracts::ExecutionTimeouts> {
        crate::provider_transport::resolve_transport_execution_timeouts(transport)
    }
}

fn admin_provider_transport_proxy_snapshot(value: &Value) -> Option<ProxySnapshot> {
    let Some(object) = value.as_object() else {
        return Some(crate::state::unavailable_proxy_snapshot(
            "admin_connector_proxy_invalid",
        ));
    };
    if object.get("enabled").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let Some(proxy_url) = object
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Some(crate::state::unavailable_proxy_snapshot(
            "admin_connector_proxy_url_unavailable",
        ));
    };
    let username = object
        .get("username")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let password = object
        .get("password")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let url = match admin_provider_transport_inject_proxy_auth(proxy_url, username, password) {
        Some(url) => url,
        None => {
            return Some(crate::state::unavailable_proxy_snapshot(
                "admin_connector_proxy_auth_unavailable",
            ));
        }
    };
    Some(ProxySnapshot {
        enabled: Some(true),
        mode: object
            .get("mode")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| admin_provider_transport_proxy_mode(Some(proxy_url))),
        node_id: None,
        label: object
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned),
        url: Some(url),
        extra: None,
    })
}

fn admin_provider_transport_inject_proxy_auth(
    proxy_url: &str,
    username: Option<&str>,
    password: Option<&str>,
) -> Option<String> {
    let username = username.filter(|value| !value.is_empty());
    let password = password.filter(|value| !value.is_empty());
    let mut parsed = Url::parse(proxy_url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h")
        || parsed.host_str().is_none()
    {
        return None;
    }
    if username.is_none() && password.is_none() {
        return Some(parsed.to_string());
    }
    let username = username?;
    parsed.set_username(username).ok()?;
    parsed.set_password(password).ok()?;
    Some(parsed.to_string())
}

fn admin_provider_transport_proxy_mode(proxy_url: Option<&str>) -> Option<String> {
    proxy_url
        .and_then(|value| {
            Url::parse(value)
                .ok()
                .map(|parsed| parsed.scheme().to_string())
        })
        .or_else(|| {
            proxy_url.and_then(|value| {
                value
                    .split_once("://")
                    .map(|(scheme, _)| scheme.trim().to_ascii_lowercase())
                    .filter(|scheme| !scheme.is_empty())
            })
        })
}

fn admin_provider_transport_string_field(config: &Map<String, Value>, key: &str) -> Option<String> {
    config
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use aether_contracts::ProxySnapshot;
    use serde_json::json;

    use super::admin_provider_transport_proxy_snapshot;

    #[test]
    fn connector_proxy_snapshot_keeps_invalid_explicit_value_fail_closed() {
        let snapshot = admin_provider_transport_proxy_snapshot(&json!("http://proxy.example:8080"))
            .expect("invalid explicit proxy should remain represented");
        assert_eq!(snapshot.mode.as_deref(), Some("unavailable"));
        assert!(snapshot.url.is_none());
    }

    #[test]
    fn connector_proxy_snapshot_keeps_missing_url_fail_closed() {
        let snapshot = admin_provider_transport_proxy_snapshot(&json!({
            "proxy_url": "http://proxy.example:8080"
        }))
        .expect("invalid explicit proxy should remain represented");
        assert_eq!(snapshot.mode.as_deref(), Some("unavailable"));
        assert!(snapshot.url.is_none());
    }

    #[test]
    fn connector_proxy_snapshot_keeps_current_object_shape() {
        assert_eq!(
            admin_provider_transport_proxy_snapshot(&json!({
                "url": "http://proxy.example:8080",
                "username": "alice",
                "password": "secret",
                "mode": "http",
                "label": "manual"
            })),
            Some(ProxySnapshot {
                enabled: Some(true),
                mode: Some("http".to_string()),
                node_id: None,
                label: Some("manual".to_string()),
                url: Some("http://alice:secret@proxy.example:8080/".to_string()),
                extra: None,
            })
        );
    }

    #[test]
    fn connector_proxy_auth_injection_failure_is_not_unauthenticated_fallback() {
        for value in [
            json!({
                "url": "http://proxy.example:8080",
                "password": "secret"
            }),
            json!({
                "url": "not a proxy url",
                "username": "alice",
                "password": "secret"
            }),
            json!({
                "url": "mailto:proxy@example.com",
                "username": "alice"
            }),
        ] {
            let snapshot = admin_provider_transport_proxy_snapshot(&value)
                .expect("invalid explicit proxy should remain represented");
            assert_eq!(snapshot.mode.as_deref(), Some("unavailable"));
            assert!(snapshot.url.is_none());
        }
    }

    #[test]
    fn disabled_connector_proxy_allows_lower_priority_resolution() {
        assert_eq!(
            admin_provider_transport_proxy_snapshot(&json!({
                "enabled": false,
                "url": "http://proxy.example:8080"
            })),
            None
        );
    }
}
