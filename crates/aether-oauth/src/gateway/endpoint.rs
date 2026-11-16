//! Identity OAuth endpoint validation and address pinning.
//!
//! None of this needs host state: the only host input is which validation policy applies
//! ([`IdentityOAuthEndpointPolicy`]), and the caller decides that through
//! [`super::ports::ExecutionRuntimeHost::is_trusted_local_endpoint`].
//!
//! Everything after the policy choice is deliberately paranoid, because this is the one
//! place where an OAuth client connects directly to a URL taken from provider
//! configuration: credentials and fragments are rejected outright, public endpoints must be
//! HTTPS, and DNS is resolved once under a timeout and an answer-count limit, with the
//! resulting addresses pinned into the client so a second resolver answer cannot redirect the
//! connection. Every pinned address must be public, except the RFC 2544 benchmarking range
//! for exact built-in origins (local DNS interception) and loopback for host-declared local
//! endpoints.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use crate::core::OAuthError;
use crate::network::OAuthTimeouts;
use crate::oauth_pure::{
    identity_oauth_origin_allows_benchmarking_dns, identity_oauth_redirect_policy,
    oauth_response_too_large, OAUTH_RESPONSE_BODY_LIMIT_BYTES,
};

/// How the target URL of a direct identity OAuth request is validated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityOAuthEndpointPolicy {
    /// A public endpoint: HTTPS only, and no private, reserved, or loopback
    /// address may appear in the resolved answer.
    PublicHttps,
    /// A local endpoint the host registered on purpose.
    ///
    /// The gateway maps its loopback provider token-URL overrides (test suite
    /// only) onto this policy; a production host never selects it. Validation
    /// still narrows to HTTP(S) on a loopback IP *literal*, so the request
    /// cannot be steered to an arbitrary private address.
    LocalOverride,
}

/// A resolved identity OAuth endpoint, ready to be pinned.
#[derive(Debug)]
pub struct ResolvedIdentityOAuthEndpoint {
    pub url: reqwest::Url,
    pub host: String,
    pub addrs: Vec<SocketAddr>,
}

/// Parse `raw_url` and enforce the scheme rules for `policy`.
pub fn parse_identity_oauth_endpoint(
    raw_url: &str,
    policy: IdentityOAuthEndpointPolicy,
) -> Result<(reqwest::Url, String, u16), OAuthError> {
    let url = reqwest::Url::parse(raw_url)
        .map_err(|_| OAuthError::transport("identity OAuth endpoint URL is invalid"))?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(OAuthError::transport(
            "identity OAuth endpoint must not contain credentials or a fragment",
        ));
    }
    let host = url
        .host_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| OAuthError::transport("identity OAuth endpoint is missing a host"))?;
    match policy {
        IdentityOAuthEndpointPolicy::PublicHttps if url.scheme() != "https" => {
            return Err(OAuthError::transport(
                "identity OAuth endpoint must use HTTPS",
            ));
        }
        IdentityOAuthEndpointPolicy::LocalOverride => {
            let is_loopback_literal = host
                .parse::<IpAddr>()
                .is_ok_and(|address| address.is_loopback());
            if !matches!(url.scheme(), "http" | "https") || !is_loopback_literal {
                return Err(OAuthError::transport(
                    "local identity OAuth endpoint must use a loopback IP literal",
                ));
            }
        }
        IdentityOAuthEndpointPolicy::PublicHttps => {}
    }
    let port = url
        .port_or_known_default()
        .ok_or_else(|| OAuthError::transport("identity OAuth endpoint is missing a port"))?;
    Ok((url, host, port))
}

/// Reject a resolved address set that `policy` does not allow.
pub fn validate_identity_oauth_resolved_addrs(
    url: &reqwest::Url,
    addrs: &[SocketAddr],
    policy: IdentityOAuthEndpointPolicy,
) -> Result<(), OAuthError> {
    if addrs.is_empty() {
        return Err(OAuthError::transport(
            "identity OAuth endpoint DNS resolution returned no addresses",
        ));
    }
    if policy == IdentityOAuthEndpointPolicy::LocalOverride {
        if addrs.iter().all(|addr| addr.ip().is_loopback()) {
            return Ok(());
        }
        return Err(OAuthError::transport(
            "local identity OAuth endpoint must resolve only to loopback addresses",
        ));
    }
    let allows_benchmarking_dns = identity_oauth_origin_allows_benchmarking_dns(url);
    if addrs.iter().any(|addr| {
        aether_http::is_private_or_reserved_ip(addr.ip())
            && !(allows_benchmarking_dns && aether_http::is_ipv4_benchmarking_fake_ip(addr.ip()))
    }) {
        return Err(OAuthError::transport(
            "identity OAuth endpoint resolves to a private or reserved address",
        ));
    }
    Ok(())
}

/// Resolve and validate an identity OAuth endpoint.
pub async fn resolve_identity_oauth_endpoint(
    raw_url: &str,
    policy: IdentityOAuthEndpointPolicy,
) -> Result<ResolvedIdentityOAuthEndpoint, OAuthError> {
    let (url, host, port) = parse_identity_oauth_endpoint(raw_url, policy)?;
    let addrs = if let Ok(ip) = host.parse::<IpAddr>() {
        vec![SocketAddr::new(ip, port)]
    } else {
        aether_http::lookup_host_with_limits(
            host.as_str(),
            port,
            aether_http::DEFAULT_DNS_LOOKUP_TIMEOUT,
        )
        .await
        .map_err(|_| OAuthError::transport("identity OAuth endpoint DNS resolution failed"))?
    };
    validate_identity_oauth_resolved_addrs(&url, &addrs, policy)?;
    Ok(ResolvedIdentityOAuthEndpoint { url, host, addrs })
}

/// Build a client that connects *only* to the already validated `addrs`.
pub fn build_pinned_identity_oauth_client(
    host: &str,
    addrs: &[SocketAddr],
    timeouts: OAuthTimeouts,
) -> Result<reqwest::Client, OAuthError> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(identity_oauth_redirect_policy())
        .connect_timeout(Duration::from_millis(timeouts.connect_ms))
        .read_timeout(Duration::from_millis(timeouts.read_ms))
        .timeout(Duration::from_millis(timeouts.total_ms))
        .resolve_to_addrs(host, addrs)
        .build()
        .map_err(|_| OAuthError::transport("identity OAuth HTTP client initialization failed"))
}

/// Read a direct OAuth response body, refusing to buffer past
/// [`OAUTH_RESPONSE_BODY_LIMIT_BYTES`].
pub async fn collect_identity_oauth_response_body(
    mut response: reqwest::Response,
) -> Result<Vec<u8>, OAuthError> {
    if response
        .content_length()
        .is_some_and(|length| length > OAUTH_RESPONSE_BODY_LIMIT_BYTES as u64)
    {
        return Err(oauth_response_too_large());
    }

    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| OAuthError::transport("identity OAuth response body read failed"))?
    {
        if chunk.len() > OAUTH_RESPONSE_BODY_LIMIT_BYTES.saturating_sub(body.len()) {
            return Err(oauth_response_too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::{
        parse_identity_oauth_endpoint, resolve_identity_oauth_endpoint,
        validate_identity_oauth_resolved_addrs, IdentityOAuthEndpointPolicy,
    };
    use crate::oauth_pure::identity_oauth_origin_allows_benchmarking_dns;
    use std::net::SocketAddr;

    #[tokio::test]
    async fn private_ip_literal_is_rejected_before_connect() {
        let error = resolve_identity_oauth_endpoint(
            "https://127.0.0.1/token",
            IdentityOAuthEndpointPolicy::PublicHttps,
        )
        .await
        .expect_err("loopback identity endpoint must be rejected");

        assert!(error.to_string().contains("private or reserved"));
    }

    #[test]
    fn public_https_endpoint_and_resolved_addresses_are_accepted_without_dns() {
        let (url, host, port) = parse_identity_oauth_endpoint(
            "https://oauth.example.test/token?flow=login",
            IdentityOAuthEndpointPolicy::PublicHttps,
        )
        .expect("public HTTPS URL should parse");
        let addrs = ["8.8.8.8:443".parse::<SocketAddr>().unwrap()];

        assert_eq!(url.scheme(), "https");
        assert_eq!(host, "oauth.example.test");
        assert_eq!(port, 443);
        validate_identity_oauth_resolved_addrs(
            &url,
            &addrs,
            IdentityOAuthEndpointPolicy::PublicHttps,
        )
        .expect("controlled public address should pass validation");
    }

    #[test]
    fn identity_oauth_rejects_credentials_fragments_and_any_private_dns_answer() {
        assert!(parse_identity_oauth_endpoint(
            "https://user:secret@example.test/token",
            IdentityOAuthEndpointPolicy::PublicHttps,
        )
        .is_err());
        assert!(parse_identity_oauth_endpoint(
            "https://example.test/token#secret",
            IdentityOAuthEndpointPolicy::PublicHttps,
        )
        .is_err());
        assert!(parse_identity_oauth_endpoint(
            "http://example.test/token",
            IdentityOAuthEndpointPolicy::PublicHttps,
        )
        .is_err());

        let mixed = [
            "8.8.8.8:443".parse::<SocketAddr>().unwrap(),
            "10.0.0.4:443".parse::<SocketAddr>().unwrap(),
        ];
        assert!(validate_identity_oauth_resolved_addrs(
            &reqwest::Url::parse("https://example.test/token").unwrap(),
            &mixed,
            IdentityOAuthEndpointPolicy::PublicHttps,
        )
        .is_err());
    }

    #[test]
    fn local_override_policy_only_allows_loopback_literals() {
        let (_, host, port) = parse_identity_oauth_endpoint(
            "http://127.0.0.1:32123/token",
            IdentityOAuthEndpointPolicy::LocalOverride,
        )
        .expect("explicit local loopback URL should parse");
        assert_eq!(host, "127.0.0.1");
        assert_eq!(port, 32123);
        validate_identity_oauth_resolved_addrs(
            &reqwest::Url::parse("http://127.0.0.1:32123/token").unwrap(),
            &["127.0.0.1:32123".parse().unwrap()],
            IdentityOAuthEndpointPolicy::LocalOverride,
        )
        .expect("loopback resolution should be accepted for a local override endpoint");

        assert!(parse_identity_oauth_endpoint(
            "http://10.0.0.1/token",
            IdentityOAuthEndpointPolicy::LocalOverride,
        )
        .is_err());
        assert!(parse_identity_oauth_endpoint(
            "http://localhost/token",
            IdentityOAuthEndpointPolicy::LocalOverride,
        )
        .is_err());
        assert!(validate_identity_oauth_resolved_addrs(
            &reqwest::Url::parse("http://10.0.0.1/token").unwrap(),
            &["10.0.0.1:80".parse().unwrap()],
            IdentityOAuthEndpointPolicy::LocalOverride,
        )
        .is_err());
    }

    #[test]
    fn identity_oauth_benchmarking_dns_is_exact_origin_only() {
        let fake = "198.18.75.234:443".parse::<SocketAddr>().unwrap();
        let trusted = reqwest::Url::parse("https://CONNECT.LINUX.DO/oauth2/token").unwrap();
        assert!(identity_oauth_origin_allows_benchmarking_dns(&trusted));
        assert!(validate_identity_oauth_resolved_addrs(
            &trusted,
            &[fake],
            IdentityOAuthEndpointPolicy::PublicHttps,
        )
        .is_ok());

        for raw_url in [
            "https://connect.linux.do:8443/oauth2/token",
            "https://connect.linux.do.evil.test/oauth2/token",
            "http://connect.linux.do/oauth2/token",
            "https://oauth.example.test/token",
        ] {
            let url = reqwest::Url::parse(raw_url).unwrap();
            assert!(!identity_oauth_origin_allows_benchmarking_dns(&url));
            assert!(validate_identity_oauth_resolved_addrs(
                &url,
                &[fake],
                IdentityOAuthEndpointPolicy::PublicHttps,
            )
            .is_err());
        }

        let mixed = [fake, "127.0.0.1:443".parse::<SocketAddr>().unwrap()];
        assert!(validate_identity_oauth_resolved_addrs(
            &trusted,
            &mixed,
            IdentityOAuthEndpointPolicy::PublicHttps,
        )
        .is_err());
    }
}
