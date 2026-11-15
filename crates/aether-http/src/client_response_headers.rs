//! The client-facing response header boundary.
//!
//! These rules decide which provider-supplied headers may survive to the
//! client. They live in this crate because both the provider transport pipeline
//! and the gateway response builder must apply exactly the same boundary; a
//! copy in either layer would let the two disagree.

use std::collections::BTreeMap;

use http::header::{CONNECTION, LOCATION};

use crate::connection_declared_header_names;

/// Upstream response headers that must never be forwarded to the client.
pub fn should_skip_response_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "set-cookie"
        || name.starts_with("x-aether-")
        // CORS is a gateway policy. If an upstream can supply these fields,
        // it can opt an otherwise-disallowed browser origin into reading a
        // credentialed gateway response after the CORS middleware declines
        // to add its own headers.
        || name.starts_with("access-control-")
        // Browser security policy is owned by the gateway.  Besides weakening
        // active-content protections, an upstream-controlled report-only
        // policy / Reporting API endpoint can make a browser disclose gateway
        // URLs and diagnostics to an attacker-controlled collector.
        || name.starts_with("content-security-policy")
        // These response headers are interpreted by common reverse proxies
        // and application servers as privileged internal redirects or local
        // file-send instructions. Upstream providers are untrusted at this
        // boundary and must not be able to make the gateway's front proxy
        // fetch an internal URL or disclose a local file.
        || name.starts_with("x-accel-")
        || matches!(
            name.as_str(),
            "accept-ch"
                | "alt-svc"
                | "authentication-info"
                | "connection"
                | "clear-site-data"
                | "content-length"
                | "critical-ch"
                | "keep-alive"
                | "nel"
                | "proxy-authenticate"
                | "proxy-authentication-info"
                | "proxy-authorization"
                | "proxy-connection"
                | "referrer-policy"
                | "refresh"
                | "report-to"
                | "reporting-endpoints"
                | "strict-transport-security"
                | "te"
                | "timing-allow-origin"
                | "trailer"
                | "transfer-encoding"
                | "upgrade"
                | "x-content-type-options"
                | "x-httpd-send-file"
                | "x-lighttpd-send-file"
                | "x-litespeed-location"
                | "x-reproxy-url"
                | "x-send-file"
                | "x-sendfile"
                | "x-sendfile2"
        )
}

/// [`should_skip_response_header`] plus the gateway's `location` rule.
pub fn should_skip_client_response_header(name: &str) -> bool {
    should_skip_response_header(name)
        // A provider Location is relative to the provider, not to the gateway.
        // Forwarding it lets redirect-following clients bypass the gateway and
        // can disclose their gateway Authorization header to another origin.
        // Keep Location available inside execution reports, but never expose
        // it on the client-facing response boundary.
        || name.eq_ignore_ascii_case(LOCATION.as_str())
}

/// Applies the client-facing boundary filter to a candidate header map.
///
/// Recording the result, rather than the pre-filter map, keeps usage reports
/// aligned with what can actually reach the client: rules may set `location`
/// or `x-aether-*`, but those never survive the boundary.
pub fn filter_client_response_headers(
    headers: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let connection_declared = connection_declared_header_names(
        headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case(CONNECTION.as_str()))
            .map(|(_, value)| value.as_str()),
    );
    headers
        .iter()
        .filter(|(name, _)| {
            !should_skip_client_response_header(name)
                && !connection_declared.contains(&name.to_ascii_lowercase())
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::should_skip_response_header;

    /// The blocked set is a security boundary, not a convenience list: every
    /// entry is a header an upstream could use to reconfigure the client or an
    /// intermediary.
    #[test]
    fn upstream_response_header_filter_blocks_privileged_server_control_headers() {
        for name in [
            "set-cookie",
            "Set-Cookie",
            "x-aether-control-executed",
            "X-Aether-Future-Control",
            "Access-Control-Allow-Origin",
            "Access-Control-Allow-Credentials",
            "Access-Control-Expose-Headers",
            "Accept-CH",
            "Alt-Svc",
            "Authentication-Info",
            "Content-Security-Policy",
            "Content-Security-Policy-Report-Only",
            "Clear-Site-Data",
            "Content-Length",
            "Critical-CH",
            "NEL",
            "Proxy-Authentication-Info",
            "Referrer-Policy",
            "Refresh",
            "Report-To",
            "Reporting-Endpoints",
            "Strict-Transport-Security",
            "Timing-Allow-Origin",
            "X-Content-Type-Options",
            "X-Accel-Redirect",
            "x-accel-expires",
            "X-Sendfile",
            "X-Sendfile2",
            "X-Send-File",
            "X-HTTPD-Send-File",
            "X-LIGHTTPD-send-file",
            "X-LiteSpeed-Location",
            "X-Reproxy-URL",
        ] {
            assert!(
                should_skip_response_header(name),
                "upstream response header should be blocked: {name}"
            );
        }
        assert!(!should_skip_response_header("content-type"));
        assert!(!should_skip_response_header("x-proxy-timing"));
        // WWW-Authenticate is an end-to-end challenge used by legitimate
        // provider APIs (for example Bearer realm/error challenges). It is not
        // a proxy control header and must remain available to SDK clients.
        assert!(!should_skip_response_header("WWW-Authenticate"));
    }
}
