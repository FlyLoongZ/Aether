//! LDAP configuration validation.
//!
//! The rules a stored `module.auth.ldap` record has to satisfy before anything may
//! use it. The gateway's login path, the public module-status payload and the admin
//! import/export endpoints must apply the same rules, so one implementation lives
//! below all of them.
//!
//! Fixtures stand up an in-process `mockldap://` endpoint, and accepting that scheme
//! in a production build would make the transport check meaningless. It is therefore
//! accepted only when this crate is built for tests (`cfg(test)`) or a dependent
//! crate turns on the `testkit` feature, which is why the canonical entry points are
//! feature-gated and the `*_strict` variants exist for `aether-admin`.

use aether_data_contracts::repository::auth_modules::StoredLdapModuleConfig;
use url::Url;

/// Whether the test-only `mockldap` transport scheme is accepted by the
/// canonical entry points of this module.
const ACCEPT_TEST_TRANSPORT: bool = cfg!(any(test, feature = "testkit"));

/// Validate an LDAP module record end-to-end: the transport endpoint plus every
/// data-shape field.
pub fn ldap_module_config_is_valid(config: Option<&StoredLdapModuleConfig>) -> bool {
    ldap_module_config_is_valid_with(config, normalize_ldap_transport_server_url)
}

/// [`ldap_module_config_is_valid`] without the test-only `mockldap` transport.
pub fn ldap_module_config_is_valid_strict(config: Option<&StoredLdapModuleConfig>) -> bool {
    ldap_module_config_is_valid_with(config, normalize_ldap_transport_server_url_strict)
}

fn ldap_module_config_is_valid_with(
    config: Option<&StoredLdapModuleConfig>,
    normalize_transport: fn(&str, bool) -> Option<String>,
) -> bool {
    let Some(config) = config else {
        return false;
    };
    normalize_transport(&config.server_url, config.use_starttls).is_some()
        && ldap_module_config_fields_are_valid(config)
}

/// Validate LDAP configuration fields other than the transport endpoint.
///
/// Keeping this separate lets gateway test builds use their in-process
/// `mockldap` transport while sharing every production data-shape check.
pub fn ldap_module_config_fields_are_valid(config: &StoredLdapModuleConfig) -> bool {
    let search_filter = config
        .user_search_filter
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("(uid={username})");
    let username_attr = config
        .username_attr
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("uid");
    let email_attr = config
        .email_attr
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("mail");
    let display_name_attr = config
        .display_name_attr
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("cn");

    ldap_distinguished_name_is_valid(&config.bind_dn)
        && ldap_distinguished_name_is_valid(&config.base_dn)
        && ldap_search_filter_is_valid(search_filter)
        && ldap_attribute_description_is_valid(username_attr)
        && ldap_attribute_description_is_valid(email_attr)
        && ldap_attribute_description_is_valid(display_name_attr)
        && config
            .bind_password_encrypted
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .is_some()
}

/// Validate the bounded LDAP user filter shape used by the gateway login
/// implementation.  This pure helper is shared by admin status/validation
/// code so an imported malformed filter cannot be reported as active.
pub fn ldap_search_filter_is_valid(value: &str) -> bool {
    if value.chars().any(char::is_control) {
        return false;
    }
    let value = value.trim();
    if value.is_empty()
        || value.len() > 200
        || !value.contains("{username}")
        || !value.starts_with('(')
        || !value.ends_with(')')
    {
        return false;
    }

    let mut depth = 0i32;
    let mut max_depth = 0i32;
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '(' => {
                depth += 1;
                max_depth = max_depth.max(depth);
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
                // A valid LDAP filter has one outer pair. Reaching depth zero
                // before EOF would allow a second top-level expression.
                if depth == 0 && chars.peek().is_some() {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0 && max_depth <= 5
}

/// Validate a DN as bounded, protocol-safe configuration data.
/// Re-parsing the full RFC 4514 grammar would add compatibility risk without
/// preventing filter injection, so only control characters and unbounded values are
/// rejected.
pub fn ldap_distinguished_name_is_valid(value: &str) -> bool {
    if value.chars().any(char::is_control) {
        return false;
    }
    let value = value.trim();
    !value.is_empty() && value.len() <= 4096
}

/// Validate an RFC 4512 AttributeDescription used both for requested LDAP
/// attributes and, for the default username lookup, as filter syntax.
pub fn ldap_attribute_description_is_valid(value: &str) -> bool {
    if value.chars().any(char::is_control) {
        return false;
    }
    let value = value.trim();
    if value.is_empty() || value.len() > 128 || !value.is_ascii() {
        return false;
    }

    let mut parts = value.split(';');
    let Some(attribute_type) = parts.next() else {
        return false;
    };
    if !ldap_attribute_type_is_valid(attribute_type) {
        return false;
    }
    parts.all(|option| {
        !option.is_empty()
            && option
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn ldap_attribute_type_is_valid(value: &str) -> bool {
    let mut bytes = value.bytes();
    if value
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
    {
        return bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    }

    let mut components = value.split('.');
    let Some(first) = components.next() else {
        return false;
    };
    let Some(second) = components.next() else {
        return false;
    };
    ldap_oid_component_is_valid(first)
        && ldap_oid_component_is_valid(second)
        && components.all(ldap_oid_component_is_valid)
}

fn ldap_oid_component_is_valid(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && (value.len() == 1 || !value.starts_with('0'))
}

/// Parse and canonicalize an LDAP transport endpoint.
/// A simple bind carries credentials, so plaintext `ldap://` is valid only with
/// StartTLS. Private and loopback hosts are deliberately allowed: this is a transport
/// integrity check, not an outbound SSRF policy.
pub fn normalize_ldap_transport_server_url(raw: &str, use_starttls: bool) -> Option<String> {
    normalize_ldap_transport_server_url_inner(raw, use_starttls, ACCEPT_TEST_TRANSPORT)
}

/// [`normalize_ldap_transport_server_url`] without the test-only `mockldap`
/// transport.  Production validation and `aether-admin` use this.
pub fn normalize_ldap_transport_server_url_strict(raw: &str, use_starttls: bool) -> Option<String> {
    normalize_ldap_transport_server_url_inner(raw, use_starttls, false)
}

/// Test-only variant used by gateway fixtures that emulate an LDAP endpoint
/// with the `mockldap://` scheme.  Production callers must use
/// [`normalize_ldap_transport_server_url`].
#[doc(hidden)]
pub fn normalize_ldap_transport_server_url_for_tests(
    raw: &str,
    use_starttls: bool,
) -> Option<String> {
    normalize_ldap_transport_server_url_inner(raw, use_starttls, true)
}

/// Parse and canonicalize an LDAP transport endpoint.
/// Validates the URL shape and strips URL-controlled request data (credentials, query,
/// fragment, path). No IP allow or deny policy: LDAP servers commonly sit on private
/// networks, and reachability belongs to the outbound transport layer.
fn normalize_ldap_transport_server_url_inner(
    raw: &str,
    use_starttls: bool,
    allow_mockldap: bool,
) -> Option<String> {
    if raw.chars().any(char::is_control) {
        return None;
    }
    let raw = raw.trim();
    if raw.is_empty() || raw.contains('@') {
        return None;
    }
    let candidate = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("ldap://{raw}")
    };
    let Ok(mut parsed) = Url::parse(&candidate) else {
        return None;
    };
    let scheme = parsed.scheme().to_ascii_lowercase();
    let secure_transport = match scheme.as_str() {
        "ldaps" => true,
        "ldap" => use_starttls,
        "mockldap" => allow_mockldap,
        _ => false,
    };
    if !secure_transport
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || (parsed.path() != "" && parsed.path() != "/")
    {
        return None;
    }
    let host = parsed
        .host_str()?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    parsed.set_host(Some(&host)).ok()?;
    let default_port = match scheme.as_str() {
        "ldaps" => Some(636),
        "ldap" => Some(389),
        "mockldap" => None,
        _ => None,
    };
    if default_port.is_some_and(|port| parsed.port() == Some(port)) {
        parsed.set_port(None).ok()?;
    }
    Some(parsed.to_string().trim_end_matches('/').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(server_url: &str, use_starttls: bool) -> StoredLdapModuleConfig {
        StoredLdapModuleConfig {
            server_url: server_url.to_string(),
            bind_dn: "cn=bind,dc=example,dc=com".to_string(),
            bind_password_encrypted: Some("sealed-password".to_string()),
            base_dn: "dc=example,dc=com".to_string(),
            user_search_filter: Some("(uid={username})".to_string()),
            username_attr: Some("uid".to_string()),
            email_attr: Some("mail".to_string()),
            display_name_attr: Some("cn".to_string()),
            is_enabled: true,
            is_exclusive: false,
            use_starttls,
            connect_timeout: Some(10),
        }
    }

    #[test]
    fn ldap_module_validation_requires_an_encrypted_transport() {
        assert!(ldap_module_config_is_valid_strict(Some(&config(
            "ldaps://ldap.internal.example:636",
            false,
        ))));
        assert!(ldap_module_config_is_valid_strict(Some(&config(
            "ldap://10.0.0.7:389",
            true,
        ))));
        assert!(!ldap_module_config_is_valid_strict(Some(&config(
            "ldap://10.0.0.7:389",
            false,
        ))));
        assert!(!ldap_module_config_is_valid_strict(Some(&config(
            "ldaps://user:password@ldap.internal.example",
            false,
        ))));
        assert!(!ldap_module_config_is_valid_strict(Some(&config(
            "ldaps://ldap.internal.example?secret=1",
            false,
        ))));
        assert!(!ldap_module_config_is_valid_strict(Some(&config(
            "ldaps://ldap.internal.example#fragment",
            false,
        ))));
        assert!(normalize_ldap_transport_server_url_strict(
            "mockldap://ldap.internal.example",
            false
        )
        .is_none());
        assert!(normalize_ldap_transport_server_url_for_tests(
            "mockldap://ldap.internal.example",
            false,
        )
        .is_some());
    }
}
