//! The destination descriptors a stored notification secret is sealed against.
//!
//! A ciphertext is bound to the destination it was produced for, and the binding is
//! the purpose string of the envelope: the stack computes it from exactly the fields
//! canonicalized here. The two definitions are inseparable, which is what makes a
//! binding unforgeable by a value read from a different record.
//!
//! `aether-notification` builds its transport configuration from the same structs,
//! so it re-exports them instead of keeping a second definition that could drift
//! from the purpose string.

/// The SMTP destination a stored password is sealed against.
/// Moving the password to a different host, port, user or encryption mode produces a
/// different binding, so a lifted ciphertext cannot be replayed elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtpPasswordBinding {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub use_tls: bool,
    pub use_ssl: bool,
}

/// Build the binding for a configured SMTP destination, or `None` when the
/// fields cannot form one (blank host/user, NUL, CR/LF).
pub fn smtp_password_binding(
    host: &str,
    port: u16,
    user: Option<&str>,
    use_tls: bool,
    use_ssl: bool,
) -> Option<SmtpPasswordBinding> {
    let host = host.trim();
    let user = user.unwrap_or("").trim();
    if host.is_empty()
        || user.is_empty()
        || host.contains('\0')
        || user.contains('\0')
        || host.bytes().any(|byte| matches!(byte, b'\r' | b'\n'))
        || user.bytes().any(|byte| matches!(byte, b'\r' | b'\n'))
    {
        return None;
    }
    Some(SmtpPasswordBinding {
        host: host.to_ascii_lowercase(),
        port,
        user: user.to_string(),
        use_tls,
        use_ssl,
    })
}

/// The Bark destination a stored device key is sealed against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarkDeviceKeyBinding {
    pub server_url: String,
}

/// Canonicalize the Bark base URL before it participates in a secret binding.
/// Host spelling and default ports are normalized so equivalent destinations
/// use the same binding, while credentials and URL-controlled request data are
/// rejected entirely.
pub fn canonical_bark_server_url(raw: &str) -> Option<String> {
    if raw.contains('\0') {
        return None;
    }
    let raw = raw.trim().trim_end_matches('/');
    if raw.is_empty() || raw.contains('@') {
        return None;
    }
    let mut parsed = url::Url::parse(raw).ok()?;
    if !matches!(parsed.scheme(), "https" | "http")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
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
    let default_port = if parsed.scheme() == "https" { 443 } else { 80 };
    if parsed.port() == Some(default_port) {
        parsed.set_port(None).ok()?;
    }
    Some(parsed.as_str().trim_end_matches('/').to_string())
}

/// Build the device-key binding for a Bark server URL.
pub fn bark_device_key_binding(server_url: &str) -> Option<BarkDeviceKeyBinding> {
    Some(BarkDeviceKeyBinding {
        server_url: canonical_bark_server_url(server_url)?,
    })
}
