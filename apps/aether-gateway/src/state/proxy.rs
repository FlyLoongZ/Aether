use aether_contracts::{ProxySnapshot, PROXY_NODE_GENERATION_EXTRA_KEY};
use aether_crypto::{looks_like_python_fernet_ciphertext, SecretKey};
use serde_json::{Map, Value};
use std::future::Future;

use aether_provider_transport::proxy_config::{
    json_field_is_explicit, json_string_field, proxy_enabled, proxy_mode_from_url,
    proxy_snapshot_from_object, proxy_url_with_node_auth,
};

use super::AppState;
use crate::provider_transport::GatewayProviderTransportSnapshot;
use crate::GatewayError;
use aether_system_config::{
    open_runtime_secret_payload_with_encryption_key, runtime_secret_payload_is_sealed,
    runtime_secret_uses_previous_key, seal_runtime_secret_payload_with_encryption_key,
};

const PROXY_NODE_PASSWORD_LEGACY_SECRET_PURPOSE: &str = "proxy-node-password";
const PROXY_NODE_SECRET_ENVELOPE_FAMILY_PREFIX: &str = "aether-proxy-node-secret-";
const PROXY_NODE_SECRET_V2_PREFIX: &str = "aether-proxy-node-secret-v2:";
const RUNTIME_SECRET_ENVELOPE_FAMILY_PREFIX: &str = "aether-runtime-secret-";
const PROXY_NODE_BOUND_PURPOSE_VERSION: &str = "proxy-node-secret-bound-v2";
const PROXY_NODE_PASSWORD_SCOPE: &str = "manual-proxy";
const PROXY_NODE_PASSWORD_FIELD: &str = "password";
const PROXY_NODE_SECRET_MIGRATION_RETRIES: usize = 8;
const PROXY_UNAVAILABLE_REASON_EXTRA_KEY: &str = "aether_proxy_unavailable_reason";

pub(crate) fn unavailable_proxy_snapshot(reason: &str) -> ProxySnapshot {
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

fn proxy_node_password_error() -> GatewayError {
    GatewayError::Internal("stored proxy node password cannot be decrypted".to_string())
}

fn proxy_node_secret_is_v2(value: &str) -> bool {
    SecretKey::matches_envelope(value) || value.starts_with(PROXY_NODE_SECRET_V2_PREFIX)
}

fn proxy_node_bound_secret_purpose(scope: &str, field: &str, node_id: &str) -> String {
    format!(
        "{PROXY_NODE_BOUND_PURPOSE_VERSION}\0scope-bytes={}\0{scope}\0field-bytes={}\0{field}\0node-id-bytes={}\0{node_id}",
        scope.len(),
        field.len(),
        node_id.len(),
    )
}

fn seal_proxy_node_secret_v2_with_encryption_key(
    encryption_key: Option<&str>,
    scope: &str,
    field: &str,
    node_id: &str,
    plaintext: &str,
) -> Option<String> {
    let purpose = proxy_node_bound_secret_purpose(scope, field, node_id);
    seal_runtime_secret_payload_with_encryption_key(encryption_key, &purpose, plaintext)
}

fn open_proxy_node_secret_v2_with_encryption_key(
    encryption_key: Option<&str>,
    previous_encryption_key: Option<&str>,
    scope: &str,
    field: &str,
    node_id: &str,
    stored: &str,
) -> Option<String> {
    // The distinct outer envelope is security-significant. A v2 binding
    // failure must never be retried with the unbound legacy purpose.
    let purpose = proxy_node_bound_secret_purpose(scope, field, node_id);
    let sealed = if SecretKey::matches_envelope(stored) {
        stored
    } else {
        stored.strip_prefix(PROXY_NODE_SECRET_V2_PREFIX)?
    };
    open_runtime_secret_payload_with_encryption_key(
        encryption_key,
        previous_encryption_key,
        &purpose,
        sealed,
    )
}

fn incoming_proxy_node_secret_is_ciphertext(value: &str) -> bool {
    let value = value.trim();
    SecretKey::matches_envelope(value)
        || value.starts_with(PROXY_NODE_SECRET_ENVELOPE_FAMILY_PREFIX)
        || value.starts_with(RUNTIME_SECRET_ENVELOPE_FAMILY_PREFIX)
        || looks_like_python_fernet_ciphertext(value)
}

/// Seals a proxy node password the way the gateway stores it.
///
/// Test fixtures used to write the password in clear text, which the reader
/// accepted through a plaintext fallback. That fallback is gone (a value that is
/// not ciphertext is now rejected), so fixtures have to store what production
/// stores: a bare `aether-secret:v1` envelope bound to the node.
#[cfg(test)]
pub(crate) fn seal_proxy_node_password_for_tests(node_id: &str, plaintext: &str) -> String {
    seal_proxy_node_secret_v2_with_encryption_key(
        // Same fallback the runtime uses when no key is configured.
        Some(crate::tests::DEV_FERNET_KEY),
        PROXY_NODE_PASSWORD_SCOPE,
        PROXY_NODE_PASSWORD_FIELD,
        node_id,
        plaintext,
    )
    .expect("proxy node password should seal for tests")
}

impl AppState {
    pub(super) fn protect_proxy_node_password(
        &self,
        node_id: &str,
        plaintext: &str,
    ) -> Result<String, GatewayError> {
        if incoming_proxy_node_secret_is_ciphertext(plaintext) {
            return Err(GatewayError::Internal(
                "proxy node password ciphertext must be created by the gateway".to_string(),
            ));
        }
        seal_proxy_node_secret_v2_with_encryption_key(
            self.encryption_key(),
            PROXY_NODE_PASSWORD_SCOPE,
            PROXY_NODE_PASSWORD_FIELD,
            node_id,
            plaintext,
        )
        .ok_or_else(|| {
            GatewayError::Internal("proxy node password encryption is unavailable".to_string())
        })
    }

    pub(crate) async fn decrypt_proxy_node_password(
        &self,
        node_id: &str,
    ) -> Result<Option<String>, GatewayError> {
        self.decrypt_proxy_node_password_with_before_compare(node_id, || async {})
            .await
    }

    async fn decrypt_proxy_node_password_with_before_compare<BeforeCompare, CompareFuture>(
        &self,
        node_id: &str,
        before_compare: BeforeCompare,
    ) -> Result<Option<String>, GatewayError>
    where
        BeforeCompare: Fn() -> CompareFuture,
        CompareFuture: Future<Output = ()>,
    {
        for _ in 0..PROXY_NODE_SECRET_MIGRATION_RETRIES {
            let Some(node) = self.find_proxy_node(node_id).await? else {
                return Ok(None);
            };
            let persistent_node_id = node.id.clone();
            let Some(observed) = node.proxy_password else {
                return Ok(None);
            };
            let observed_shape = observed.trim();
            let plaintext = if proxy_node_secret_is_v2(&observed) {
                let sealed = observed
                    .strip_prefix(PROXY_NODE_SECRET_V2_PREFIX)
                    .unwrap_or(&observed);
                let plaintext = open_proxy_node_secret_v2_with_encryption_key(
                    self.encryption_key(),
                    self.previous_encryption_key(),
                    PROXY_NODE_PASSWORD_SCOPE,
                    PROXY_NODE_PASSWORD_FIELD,
                    &persistent_node_id,
                    &observed,
                )
                .ok_or_else(proxy_node_password_error)?;
                // Re-seal below unless this is already the bare envelope sealed
                // by the current key: a v2 wrapper must drain on first read even
                // when the key is current, because a later release stops reading
                // the wrapper entirely.
                if SecretKey::matches_envelope(&observed)
                    && !runtime_secret_uses_previous_key(self.encryption_key(), sealed)
                {
                    return Ok(Some(plaintext));
                }
                plaintext
            } else {
                if observed_shape.starts_with(PROXY_NODE_SECRET_ENVELOPE_FAMILY_PREFIX)
                    || (observed_shape.starts_with(RUNTIME_SECRET_ENVELOPE_FAMILY_PREFIX)
                        && !runtime_secret_payload_is_sealed(&observed))
                    || looks_like_python_fernet_ciphertext(&observed)
                {
                    return Err(proxy_node_password_error());
                }
                // Anything that is neither the bound envelope nor a legacy
                // sealed payload is rejected: "not ciphertext" used to mean
                // "plaintext", which accepted damaged ciphertext as a password.
                if !runtime_secret_payload_is_sealed(&observed) {
                    return Err(proxy_node_password_error());
                }
                open_runtime_secret_payload_with_encryption_key(
                    self.encryption_key(),
                    self.previous_encryption_key(),
                    PROXY_NODE_PASSWORD_LEGACY_SECRET_PURPOSE,
                    &observed,
                )
                .ok_or_else(proxy_node_password_error)?
            };
            let encrypted = seal_proxy_node_secret_v2_with_encryption_key(
                self.encryption_key(),
                PROXY_NODE_PASSWORD_SCOPE,
                PROXY_NODE_PASSWORD_FIELD,
                &persistent_node_id,
                &plaintext,
            )
            .ok_or_else(|| {
                GatewayError::Internal("proxy node password encryption is unavailable".to_string())
            })?;
            before_compare().await;
            if self
                .data
                .compare_and_set_proxy_node_password(&persistent_node_id, &observed, &encrypted)
                .await
                .map_err(|err| GatewayError::Internal(err.to_string()))?
            {
                return Ok(Some(plaintext));
            }
        }

        Err(GatewayError::Internal(
            "proxy node password migration did not stabilize".to_string(),
        ))
    }

    pub(crate) async fn read_system_proxy_node_id(&self) -> Option<String> {
        self.read_system_config_json_value("system_proxy_node_id")
            .await
            .ok()
            .flatten()
            .and_then(|value| value.as_str().map(str::trim).map(ToOwned::to_owned))
            .filter(|value| !value.is_empty())
    }

    pub(crate) async fn resolve_proxy_node_snapshot(
        &self,
        node_id: Option<&str>,
    ) -> Option<ProxySnapshot> {
        let node_id = node_id.map(str::trim).filter(|value| !value.is_empty())?;
        let node = self.find_proxy_node(node_id).await.ok().flatten()?;
        if node.status.trim() != "online" {
            return None;
        }
        let proxy_password = match self.decrypt_proxy_node_password(&node.id).await {
            Ok(password) => password,
            Err(_) => return None,
        };
        let proxy_url = node
            .proxy_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())?;
        let proxy_url = proxy_url_with_node_auth(
            proxy_url,
            node.proxy_username.as_deref(),
            proxy_password.as_deref(),
        )?;
        let mut extra = Map::new();
        extra.insert(
            PROXY_NODE_GENERATION_EXTRA_KEY.to_string(),
            Value::String(node.node_generation.clone()),
        );
        Some(ProxySnapshot {
            enabled: Some(true),
            mode: proxy_mode_from_url(Some(&proxy_url)),
            node_id: Some(node.id),
            label: Some(node.name),
            url: Some(proxy_url),
            extra: Some(Value::Object(extra)),
        })
    }

    pub(crate) async fn resolve_system_proxy_snapshot(&self) -> Option<ProxySnapshot> {
        let node_id = self.read_system_proxy_node_id().await;
        let node_id = node_id.as_deref()?;
        self.resolve_proxy_node_snapshot(Some(node_id))
            .await
            .or_else(|| Some(unavailable_proxy_snapshot("system_proxy_node_unavailable")))
    }

    pub(crate) async fn resolve_transport_proxy_snapshot(
        &self,
        transport: &GatewayProviderTransportSnapshot,
    ) -> Option<ProxySnapshot> {
        self.resolve_transport_proxy_with_source(transport)
            .await
            .map(|(snapshot, _)| snapshot)
    }

    pub(crate) async fn resolve_transport_proxy_source(
        &self,
        transport: &GatewayProviderTransportSnapshot,
    ) -> Option<&'static str> {
        self.resolve_transport_proxy_with_source(transport)
            .await
            .map(|(_, source)| source)
    }

    pub(crate) async fn resolve_configured_proxy_snapshot(
        &self,
        raw: Option<&Value>,
    ) -> Option<ProxySnapshot> {
        let object = raw?.as_object()?;
        if !proxy_enabled(object) {
            return None;
        }

        if json_field_is_explicit(object, "node_id") {
            let node_id = json_string_field(object, "node_id");
            if let Some(snapshot) = self.resolve_proxy_node_snapshot(node_id.as_deref()).await {
                return Some(snapshot);
            }
            return Some(unavailable_proxy_snapshot(
                "configured_proxy_node_unavailable",
            ));
        }

        if json_field_is_explicit(object, "url") || json_field_is_explicit(object, "proxy_url") {
            let Some(snapshot) = proxy_snapshot_from_object(object) else {
                return Some(unavailable_proxy_snapshot(
                    "configured_proxy_url_unavailable",
                ));
            };
            if snapshot.url.is_none() {
                return Some(unavailable_proxy_snapshot(
                    "configured_proxy_url_unavailable",
                ));
            }
            return Some(snapshot);
        }

        None
    }

    async fn resolve_transport_proxy_with_source(
        &self,
        transport: &GatewayProviderTransportSnapshot,
    ) -> Option<(ProxySnapshot, &'static str)> {
        if let Some(snapshot) = self
            .resolve_configured_proxy_snapshot(transport.key.proxy.as_ref())
            .await
        {
            return Some((snapshot, "key"));
        }
        if let Some(snapshot) = self
            .resolve_configured_proxy_snapshot(transport.endpoint.proxy.as_ref())
            .await
        {
            return Some((snapshot, "endpoint"));
        }
        if let Some(snapshot) = self
            .resolve_configured_proxy_snapshot(transport.provider.proxy.as_ref())
            .await
        {
            return Some((snapshot, "provider"));
        }
        self.resolve_system_proxy_snapshot()
            .await
            .map(|snapshot| (snapshot, "system"))
    }
}
