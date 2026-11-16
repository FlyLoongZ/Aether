//! The provider *write* surface: the record builders behind every `POST`, `PATCH` or `PUT` that
//! creates or edits a provider, its keys or its templated endpoints.
//!
//! `normalize` holds the pure field normalizers, `provider` the provider record builder and
//! patcher plus the fixed-type template reconciler, and `keys` the key record builder and
//! patcher, the CAS update, the reveal and export payloads and the key-list payloads.
//!
//! None of these is a route, so every builder returns a record or a user-facing `String` detail
//! rather than a response: the caller decides the status code. `Result<_, String>` is that
//! validation detail (`name 为必填字段`, …), rendered as a `400`; wrapping it in a `ContractError`
//! would lose the "client's fault" classification. `Result<_, ContractError>` is the host
//! boundary: a data-layer write, an endpoint CAS or the template reconcile.

pub(crate) mod credentials;
pub mod keys;
pub(crate) mod normalize;
pub mod provider;
pub mod reveal;

/// The execution request timeout, bounded to the protocol's own range.
///
/// `Err` is a `400` detail: the console renders it under the field.
fn normalize_provider_request_timeout(value: Option<f64>) -> Result<Option<f64>, String> {
    let max = aether_contracts::MAX_EXECUTION_REQUEST_TIMEOUT_SECS as f64;
    match value {
        Some(value) if (1.0..=max).contains(&value) => Ok(Some(value)),
        Some(_) => Err(format!(
            "request_timeout 必须是 1 到 {} 之间的数字",
            aether_contracts::MAX_EXECUTION_REQUEST_TIMEOUT_SECS
        )),
        None => Ok(None),
    }
}

/// As above, for the first-byte timeout.
fn normalize_provider_stream_first_byte_timeout(value: Option<f64>) -> Result<Option<f64>, String> {
    let max = aether_contracts::MAX_EXECUTION_STREAM_FIRST_BYTE_TIMEOUT_SECS as f64;
    match value {
        Some(value) if (1.0..=max).contains(&value) => Ok(Some(value)),
        Some(_) => Err(format!(
            "stream_first_byte_timeout 必须是 1 到 {} 之间的数字",
            aether_contracts::MAX_EXECUTION_STREAM_FIRST_BYTE_TIMEOUT_SECS
        )),
        None => Ok(None),
    }
}

/// Drop the Codex fingerprint convergence switch from a provider's `config`.
///
/// Every non-`codex` write runs it, because an operator may flip `provider_type` and the switch
/// would then do nothing; the namespace goes when it was the only entry.
fn remove_codex_fingerprint_config(config_map: &mut serde_json::Map<String, serde_json::Value>) {
    let namespace = aether_provider_transport::CODEX_FINGERPRINT_CONFIG_NAMESPACE;
    let key = aether_provider_transport::CODEX_FINGERPRINT_ENABLED_CONFIG_KEY;
    let mut remove_namespace = false;
    if let Some(codex_config) = config_map
        .get_mut(namespace)
        .and_then(|value| value.as_object_mut())
    {
        codex_config.remove(key);
        remove_namespace = codex_config.is_empty();
    }
    if remove_namespace {
        config_map.remove(namespace);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_provider_request_timeout, normalize_provider_stream_first_byte_timeout,
        remove_codex_fingerprint_config,
    };
    use serde_json::json;

    #[test]
    fn provider_request_timeout_accepts_the_execution_protocol_range() {
        assert_eq!(normalize_provider_request_timeout(Some(1.0)), Ok(Some(1.0)));
        assert_eq!(
            normalize_provider_request_timeout(Some(
                aether_contracts::MAX_EXECUTION_REQUEST_TIMEOUT_SECS as f64,
            )),
            Ok(Some(
                aether_contracts::MAX_EXECUTION_REQUEST_TIMEOUT_SECS as f64,
            ))
        );
        assert!(normalize_provider_request_timeout(Some(0.0)).is_err());
        assert!(normalize_provider_request_timeout(Some(
            aether_contracts::MAX_EXECUTION_REQUEST_TIMEOUT_SECS as f64 + 1.0,
        ))
        .is_err());
        assert!(normalize_provider_request_timeout(Some(f64::NAN)).is_err());
    }

    #[test]
    fn provider_stream_first_byte_timeout_keeps_its_protocol_range() {
        assert_eq!(
            normalize_provider_stream_first_byte_timeout(Some(1.0)),
            Ok(Some(1.0))
        );
        assert_eq!(
            normalize_provider_stream_first_byte_timeout(Some(
                aether_contracts::MAX_EXECUTION_STREAM_FIRST_BYTE_TIMEOUT_SECS as f64,
            )),
            Ok(Some(
                aether_contracts::MAX_EXECUTION_STREAM_FIRST_BYTE_TIMEOUT_SECS as f64,
            ))
        );
        assert!(normalize_provider_stream_first_byte_timeout(Some(
            aether_contracts::MAX_EXECUTION_STREAM_FIRST_BYTE_TIMEOUT_SECS as f64 + 1.0,
        ))
        .is_err());
    }

    #[test]
    fn removing_fingerprint_setting_preserves_other_codex_config() {
        let mut config = json!({
            "codex": {
                "fingerprint_convergence_enabled": true,
                "pass_through_cyber_flag_interrupt": true
            },
            "other": {"kept": true}
        })
        .as_object()
        .expect("config object")
        .clone();

        remove_codex_fingerprint_config(&mut config);

        assert_eq!(
            config["codex"],
            json!({"pass_through_cyber_flag_interrupt": true})
        );
        assert_eq!(config["other"], json!({"kept": true}));
    }
}
