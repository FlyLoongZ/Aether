//! Payment-gateway config projection helpers.
//!
//! The JSON projection/flag helpers are pure value coercion and live in
//! `aether_contracts::handler_values`.  `normalize_payment_https_url` moved to
//! `aether-system-config`, next to the gateway-secret binding that seals against
//! the endpoint it vets, and is re-exported here so the admin/public call sites
//! keep one path.  `normalize_payment_callback_base_url` stays: it is a
//! config-shape rule (an absolute, query-free HTTPS base the provider redirects
//! back to), not a binding rule, and it composes the URL rule above it.

pub use aether_contracts::handler_values::{
    payment_gateway_allow_user_refund, payment_gateway_channels_config_json,
    payment_gateway_channels_json, payment_gateway_config_json,
    payment_gateway_provider_for_payment_method, payment_gateway_refund_enabled,
    payment_gateway_secret_keys_json,
};

pub use aether_system_config::normalize_payment_https_url;

pub fn normalize_payment_callback_base_url(value: &str) -> Result<String, String> {
    let normalized = normalize_payment_https_url(value, "callback_base_url")?;
    let parsed = url::Url::parse(&normalized)
        .map_err(|_| "callback_base_url must be an absolute HTTPS URL".to_string())?;
    if parsed.query().is_some() {
        return Err("callback_base_url must not contain a query string".to_string());
    }
    Ok(normalized.trim_end_matches('/').to_string())
}

#[cfg(test)]
mod tests {
    use super::{normalize_payment_callback_base_url, normalize_payment_https_url};

    #[test]
    fn payment_urls_require_absolute_https_without_embedded_credentials() {
        assert_eq!(
            normalize_payment_https_url(" https://pay.example/submit.php ", "endpoint_url"),
            Ok("https://pay.example/submit.php".to_string())
        );

        for value in [
            "javascript:alert(1)",
            "data:text/html,attack",
            "//pay.example/submit.php",
            "/submit.php",
            "http://pay.example/submit.php",
            "https://user:secret@pay.example/submit.php",
            "https://pay.example/submit.php#fragment",
            "https://127.0.0.1/submit.php",
            "https://169.254.169.254/latest/meta-data",
            "https://[::1]/submit.php",
        ] {
            assert!(
                normalize_payment_https_url(value, "endpoint_url").is_err(),
                "unsafe URL should be rejected: {value}"
            );
        }
    }

    #[test]
    fn callback_base_url_rejects_query_strings_and_trims_trailing_slashes() {
        assert_eq!(
            normalize_payment_callback_base_url("https://app.example/"),
            Ok("https://app.example".to_string())
        );
        assert!(normalize_payment_callback_base_url("https://app.example/?tenant=one").is_err());
    }
}
