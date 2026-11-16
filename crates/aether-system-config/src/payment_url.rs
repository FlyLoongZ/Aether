//! The HTTPS URL validator payment-gateway secrets are bound to.
//!
//! A gateway secret is sealed against its endpoint, so the validator that
//! canonicalizes (really: vets) that endpoint has to live next to the binding,
//! not next to the admin projection that also happens to call it. The app keeps
//! `normalize_payment_callback_base_url` because it is a config-shape rule, and
//! imports this one from here.

/// Accepts an absolute HTTPS URL with no credentials, fragment, or private or
/// reserved literal address, and returns it trimmed.
pub fn normalize_payment_https_url(value: &str, field: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let parsed =
        url::Url::parse(trimmed).map_err(|_| format!("{field} must be an absolute HTTPS URL"))?;
    if parsed.scheme() != "https"
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
    {
        return Err(format!(
            "{field} must be an absolute HTTPS URL without credentials or a fragment"
        ));
    }
    let literal_ip = match parsed.host() {
        Some(url::Host::Ipv4(address)) => Some(std::net::IpAddr::V4(address)),
        Some(url::Host::Ipv6(address)) => Some(std::net::IpAddr::V6(address)),
        Some(url::Host::Domain(_)) | None => None,
    };
    if literal_ip.is_some_and(aether_http::is_private_or_reserved_ip) {
        return Err(format!(
            "{field} must not target a private or reserved address"
        ));
    }
    Ok(trimmed.to_string())
}
