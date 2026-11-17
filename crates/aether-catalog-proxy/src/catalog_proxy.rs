//! Provider-catalog proxy credential encoding.
//!
//! The proxy fields of a provider, endpoint or key are stored twice: a runtime copy
//! the gateway rewrites, and a sealed copy that only the key ring can open.
//! Everything that decides what goes in either copy lives here: URL parsing,
//! credential merging, the sensitive-field scrub, and the v2 envelope.
//!
//! The sealing helpers take `&dyn SecretKeyRing` rather than the caller's state type.
//! They read nothing else off it, and the app's `AppState` is one implementation of
//! that port among several.
//!
//! Which row to write, and when to rewrite the stored copy, stays in
//! `state/catalog_proxy.rs`.

use aether_admin_values::provider::redaction::{
    admin_json_field_has_contextual_secrets, admin_json_field_is_sensitive,
    admin_proxy_credential_field, AdminProxyCredentialField,
};
use aether_contracts::ContractError;
use aether_crypto::{looks_like_python_fernet_ciphertext, SecretKey};
use aether_system_config::{
    open_runtime_secret_payload, runtime_secret_payload_is_sealed, seal_runtime_secret_payload,
    SecretKeyRing,
};
use percent_encoding::percent_decode_str;
use serde_json::{Map, Value};
use url::Url;

pub const PROVIDER_PROXY_USERNAME_PURPOSE: &str = "provider-catalog-provider-proxy-username";
pub const PROVIDER_PROXY_PASSWORD_PURPOSE: &str = "provider-catalog-provider-proxy-password";
pub const ENDPOINT_PROXY_USERNAME_PURPOSE: &str = "provider-catalog-endpoint-proxy-username";
pub const ENDPOINT_PROXY_PASSWORD_PURPOSE: &str = "provider-catalog-endpoint-proxy-password";
pub const KEY_PROXY_USERNAME_PURPOSE: &str = "provider-catalog-key-proxy-username";
pub const KEY_PROXY_PASSWORD_PURPOSE: &str = "provider-catalog-key-proxy-password";
pub const CATALOG_PROXY_SECRET_V2_PREFIX: &str = "aether-provider-catalog-proxy-secret-v2:";
pub const CATALOG_PROXY_BOUND_PURPOSE_VERSION: &str = "provider-catalog-proxy-credential-v2";

#[derive(Debug, Clone, Copy)]
pub enum CatalogProxyScope {
    Provider,
    Endpoint,
    Key,
}

impl CatalogProxyScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Provider => "provider",
            Self::Endpoint => "endpoint",
            Self::Key => "key",
        }
    }

    pub fn username_purpose(self) -> &'static str {
        match self {
            Self::Provider => PROVIDER_PROXY_USERNAME_PURPOSE,
            Self::Endpoint => ENDPOINT_PROXY_USERNAME_PURPOSE,
            Self::Key => KEY_PROXY_USERNAME_PURPOSE,
        }
    }

    pub fn password_purpose(self) -> &'static str {
        match self {
            Self::Provider => PROVIDER_PROXY_PASSWORD_PURPOSE,
            Self::Endpoint => ENDPOINT_PROXY_PASSWORD_PURPOSE,
            Self::Key => KEY_PROXY_PASSWORD_PURPOSE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogProxySource {
    Incoming,
    Stored,
}

pub struct CatalogProxyCredential {
    pub plaintext: String,
    pub protected: String,
    pub migration_required: bool,
}

pub fn catalog_proxy_secret_is_v2(value: &str) -> bool {
    SecretKey::matches_envelope(value) || value.starts_with(CATALOG_PROXY_SECRET_V2_PREFIX)
}

pub fn catalog_proxy_bound_purpose(
    scope: CatalogProxyScope,
    record_id: &str,
    field: &str,
) -> String {
    format!(
        "{CATALOG_PROXY_BOUND_PURPOSE_VERSION}\0scope={}\0field={field}\0record-id-bytes={}\0{record_id}",
        scope.label(),
        record_id.len()
    )
}

pub fn seal_catalog_proxy_secret_v2(
    state: &dyn SecretKeyRing,
    scope: CatalogProxyScope,
    record_id: &str,
    field: &str,
    plaintext: &str,
) -> Option<String> {
    if plaintext.contains('\0') {
        return None;
    }
    let purpose = catalog_proxy_bound_purpose(scope, record_id, field);
    seal_runtime_secret_payload(state, &purpose, plaintext)
}

pub fn open_catalog_proxy_secret_v2(
    state: &dyn SecretKeyRing,
    scope: CatalogProxyScope,
    record_id: &str,
    field: &str,
    stored: &str,
) -> Option<String> {
    // The distinct outer envelope is security-significant: a v2 binding failure
    // must never be retried with the unbound legacy purpose.
    let purpose = catalog_proxy_bound_purpose(scope, record_id, field);
    let sealed = if SecretKey::matches_envelope(stored) {
        stored
    } else {
        stored.strip_prefix(CATALOG_PROXY_SECRET_V2_PREFIX)?
    };
    open_runtime_secret_payload(state, &purpose, sealed)
        .filter(|plaintext| !plaintext.contains('\0'))
}

pub fn scrub_catalog_proxy_sensitive_fields(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    object: &mut Map<String, Value>,
    at_root: bool,
    usernames: &mut Vec<Value>,
    passwords: &mut Vec<Value>,
) -> Result<bool, ContractError> {
    let mut changed = false;
    let keys = object.keys().cloned().collect::<Vec<_>>();
    for key in keys {
        let compact_key = compact_catalog_proxy_key(&key);
        if compact_key == "hascredentials" {
            object.remove(&key);
            changed = true;
            continue;
        }

        if let Some(field) = admin_proxy_credential_field(&key) {
            let value = object
                .remove(&key)
                .expect("catalog proxy credential key should still exist");
            let canonical = at_root
                && key
                    == match field {
                        AdminProxyCredentialField::Username => "username",
                        AdminProxyCredentialField::Password => "password",
                    };
            changed |= !canonical || catalog_proxy_sensitive_value_is_unset(&value);
            match field {
                AdminProxyCredentialField::Username => usernames.push(value),
                AdminProxyCredentialField::Password => passwords.push(value),
            }
            continue;
        }

        let is_credential_container = matches!(
            compact_key.as_str(),
            "auth" | "proxyauth" | "credentials" | "proxycredentials"
        );
        if is_credential_container
            && object
                .get(&key)
                .is_some_and(|value| value.is_object() || value.is_array())
        {
            let nested_changed = scrub_catalog_proxy_sensitive_value(
                scope,
                source,
                object
                    .get_mut(&key)
                    .expect("catalog proxy credential container should still exist"),
                usernames,
                passwords,
            )?;
            changed |= nested_changed;
            let is_empty = object.get(&key).is_some_and(|value| match value {
                Value::Object(value) => value.is_empty(),
                Value::Array(value) => value.is_empty(),
                _ => false,
            });
            if is_empty {
                object.remove(&key);
                changed = true;
                continue;
            }
        }

        let value = object
            .get(&key)
            .expect("catalog proxy field should still exist");
        let is_root_proxy_url = at_root && matches!(compact_key.as_str(), "url" | "proxyurl");
        if !is_root_proxy_url && admin_json_field_has_contextual_secrets(&key, value) {
            return Err(catalog_proxy_unsupported_sensitive_error(
                scope, source, &key,
            ));
        }
        if admin_json_field_is_sensitive(&key, value) {
            if catalog_proxy_sensitive_value_is_unset(value) {
                object.remove(&key);
                changed = true;
                continue;
            }
            return Err(catalog_proxy_unsupported_sensitive_error(
                scope, source, &key,
            ));
        }

        changed |= scrub_catalog_proxy_sensitive_value(
            scope,
            source,
            object
                .get_mut(&key)
                .expect("catalog proxy nested field should still exist"),
            usernames,
            passwords,
        )?;
    }
    Ok(changed && source == CatalogProxySource::Stored)
}

pub fn scrub_catalog_proxy_sensitive_value(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    value: &mut Value,
    usernames: &mut Vec<Value>,
    passwords: &mut Vec<Value>,
) -> Result<bool, ContractError> {
    match value {
        Value::Object(object) => {
            scrub_catalog_proxy_sensitive_fields(scope, source, object, false, usernames, passwords)
        }
        Value::Array(values) => {
            let mut changed = false;
            for value in values {
                changed |= scrub_catalog_proxy_sensitive_value(
                    scope, source, value, usernames, passwords,
                )?;
            }
            Ok(changed)
        }
        _ => Ok(false),
    }
}

pub fn catalog_proxy_sensitive_value_is_unset(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(value) => value.is_empty(),
        Value::Array(value) => value.is_empty(),
        Value::Object(value) => value.is_empty(),
        _ => false,
    }
}

pub fn compact_catalog_proxy_key(key: &str) -> String {
    key.chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

pub fn parse_catalog_proxy_url(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    raw_url: &str,
) -> Result<(String, Option<String>, Option<String>), ContractError> {
    let raw_url = raw_url.trim();
    let mut parsed = Url::parse(raw_url).map_err(|_| catalog_proxy_url_error(scope, source))?;
    if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h")
        || parsed.host_str().is_none()
    {
        return Err(catalog_proxy_url_error(scope, source));
    }

    let has_non_root_path = !matches!(parsed.path(), "" | "/");
    let has_disallowed_components =
        has_non_root_path || parsed.query().is_some() || parsed.fragment().is_some();
    if has_disallowed_components && source == CatalogProxySource::Incoming {
        return Err(catalog_proxy_url_error(scope, source));
    }

    let username = (!parsed.username().is_empty() || parsed.password().is_some())
        .then(|| decode_catalog_proxy_userinfo(scope, source, parsed.username()))
        .transpose()?;
    let password = parsed
        .password()
        .map(|value| decode_catalog_proxy_userinfo(scope, source, value))
        .transpose()?
        .filter(|value| !value.is_empty());
    if username.is_some() || parsed.password().is_some() {
        parsed
            .set_username("")
            .map_err(|_| catalog_proxy_url_error(scope, source))?;
        parsed
            .set_password(None)
            .map_err(|_| catalog_proxy_url_error(scope, source))?;
    }
    parsed.set_path("");
    parsed.set_query(None);
    parsed.set_fragment(None);
    Ok((parsed.to_string(), username, password))
}

pub fn stored_catalog_proxy_url_requires_cleanup(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url.trim()) else {
        return true;
    };
    !parsed.username().is_empty()
        || parsed.password().is_some()
        || !matches!(parsed.path(), "" | "/")
        || parsed.query().is_some()
        || parsed.fragment().is_some()
}

pub fn merge_catalog_proxy_url(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    current: &mut Option<String>,
    candidate: String,
) -> Result<(), ContractError> {
    if current
        .as_ref()
        .is_some_and(|current| current != &candidate)
    {
        return Err(catalog_proxy_ambiguous_url_error(scope, source));
    }
    *current = Some(candidate);
    Ok(())
}

pub fn decode_catalog_proxy_userinfo(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    value: &str,
) -> Result<String, ContractError> {
    percent_decode_str(value)
        .decode_utf8()
        .map(|value| value.into_owned())
        .map_err(|_| catalog_proxy_url_error(scope, source))
}

pub fn merge_catalog_proxy_url_credential(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    field: &'static str,
    current: &mut Option<String>,
    candidate: Option<String>,
) -> Result<(), ContractError> {
    let Some(candidate) = candidate else {
        return Ok(());
    };
    if current
        .as_ref()
        .is_some_and(|current| current != &candidate)
    {
        return Err(catalog_proxy_ambiguous_credential_error(
            scope, source, field,
        ));
    }
    *current = Some(candidate);
    Ok(())
}

pub fn merge_catalog_proxy_credential(
    scope: CatalogProxyScope,
    record_id: &str,
    source: CatalogProxySource,
    field: &'static str,
    explicit: Option<CatalogProxyCredential>,
    from_url: Option<String>,
    state: &dyn SecretKeyRing,
) -> Result<Option<CatalogProxyCredential>, ContractError> {
    let explicit = explicit.filter(|credential| !credential.plaintext.is_empty());
    if let (Some(explicit), Some(from_url)) = (explicit.as_ref(), from_url.as_ref()) {
        if &explicit.plaintext != from_url {
            return Err(catalog_proxy_ambiguous_credential_error(
                scope, source, field,
            ));
        }
    }
    if explicit.is_some() {
        return Ok(explicit);
    }
    let Some(from_url) = from_url.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if from_url.contains('\0')
        || catalog_proxy_secret_is_v2(&from_url)
        || runtime_secret_payload_is_sealed(&from_url)
        || from_url.starts_with("aether-")
        || looks_like_python_fernet_ciphertext(&from_url)
    {
        return Err(match source {
            CatalogProxySource::Incoming => catalog_proxy_credential_error(scope, source, field),
            CatalogProxySource::Stored => catalog_proxy_storage_error(scope),
        });
    }
    let protected = seal_catalog_proxy_secret_v2(state, scope, record_id, field, &from_url)
        .ok_or_else(|| catalog_proxy_encryption_error(scope))?;
    Ok(Some(CatalogProxyCredential {
        plaintext: from_url,
        protected,
        migration_required: source == CatalogProxySource::Stored,
    }))
}

pub fn merge_catalog_proxy_explicit_credential(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    field: &'static str,
    current: &mut Option<CatalogProxyCredential>,
    candidate: Option<CatalogProxyCredential>,
) -> Result<(), ContractError> {
    let Some(candidate) = candidate.filter(|credential| !credential.plaintext.is_empty()) else {
        return Ok(());
    };
    let Some(existing) = current.as_mut() else {
        *current = Some(candidate);
        return Ok(());
    };
    if existing.plaintext != candidate.plaintext {
        return Err(catalog_proxy_ambiguous_credential_error(
            scope, source, field,
        ));
    }
    existing.migration_required |= candidate.migration_required;
    Ok(())
}

pub fn apply_catalog_proxy_credential(
    source: CatalogProxySource,
    field: &'static str,
    credential: Option<CatalogProxyCredential>,
    runtime: &mut Map<String, Value>,
    protected: &mut Map<String, Value>,
) -> bool {
    let existing = runtime.contains_key(field) || protected.contains_key(field);
    let Some(credential) = credential else {
        runtime.remove(field);
        protected.remove(field);
        return existing && source == CatalogProxySource::Stored;
    };
    runtime.insert(field.to_string(), Value::String(credential.plaintext));
    protected.insert(field.to_string(), Value::String(credential.protected));
    credential.migration_required
}

pub fn catalog_proxy_representation_error(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
) -> ContractError {
    catalog_proxy_error(
        scope,
        source,
        "proxy must be an object, URL string, or null",
    )
}

pub fn catalog_proxy_url_error(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
) -> ContractError {
    catalog_proxy_error(
        scope,
        source,
        "proxy URL must be an http, https, socks5, or socks5h origin without path, query, or fragment",
    )
}

pub fn catalog_proxy_ambiguous_url_error(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
) -> ContractError {
    catalog_proxy_error(scope, source, "proxy contains conflicting URL fields")
}

pub fn catalog_proxy_unsupported_sensitive_error(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    field: &str,
) -> ContractError {
    catalog_proxy_error(
        scope,
        source,
        &format!("proxy contains unsupported sensitive field {field}"),
    )
}

pub fn catalog_proxy_credential_error(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    field: &'static str,
) -> ContractError {
    catalog_proxy_error(
        scope,
        source,
        &format!("proxy {field} must be gateway-managed plaintext"),
    )
}

pub fn catalog_proxy_ambiguous_credential_error(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    field: &'static str,
) -> ContractError {
    catalog_proxy_error(
        scope,
        source,
        &format!("proxy URL and proxy {field} contain conflicting credentials"),
    )
}

pub fn catalog_proxy_error(
    scope: CatalogProxyScope,
    source: CatalogProxySource,
    detail: &str,
) -> ContractError {
    match source {
        CatalogProxySource::Incoming => {
            ContractError::bad_request(format!("{} {detail}", scope.label()))
        }
        CatalogProxySource::Stored => catalog_proxy_storage_error(scope),
    }
}

pub fn catalog_proxy_storage_error(scope: CatalogProxyScope) -> ContractError {
    ContractError::Internal(format!(
        "stored {} proxy credentials cannot be decrypted",
        scope.label()
    ))
}

pub fn catalog_proxy_encryption_error(scope: CatalogProxyScope) -> ContractError {
    ContractError::Internal(format!(
        "{} proxy credential encryption is unavailable",
        scope.label()
    ))
}

/// A wrapped proxy credential was read but could not be rewritten here.
pub fn warn_catalog_proxy_rewrite_skipped(scope: CatalogProxyScope) {
    tracing::warn!(
        scope = scope.label(),
        "stored proxy credential needs rewriting but no catalog writer is attached"
    );
}

pub fn catalog_proxy_migration_changed_error(scope: CatalogProxyScope) -> ContractError {
    ContractError::Internal(format!(
        "stored {} proxy changed during credential migration",
        scope.label()
    ))
}

pub fn catalog_proxy_migration_unstable_error(scope: CatalogProxyScope) -> ContractError {
    ContractError::Internal(format!(
        "stored {} proxy credential migration did not stabilize",
        scope.label()
    ))
}
