//! Pure helpers extracted from the gateway; must stay non-`async` and state-free.
//!
//! These are the identity-OAuth transport-policy pieces that used to live in
//! `apps/aether-gateway/src/oauth/http_executor.rs`: proxy rejection, endpoint
//! origin policy, request-header shaping and response-body decoding. None of
//! them takes `AppState`, references a gateway-side `crate::` item, or performs
//! I/O, so they belong next to the rest of the shared OAuth abstractions.

use std::collections::BTreeMap;
use std::io::Read;

use aether_contracts::{ProxySnapshot, EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER};
use flate2::read::{DeflateDecoder, GzDecoder};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_TYPE};

use crate::core::OAuthError;
use crate::network::OAuthNetworkPolicy;

/// Upper bound for a decoded OAuth response body.
pub const OAUTH_RESPONSE_BODY_LIMIT_BYTES: usize = 4 * 1024 * 1024;

// Some local DNS interception deployments return RFC 2544's benchmarking
// range (198.18.0.0/15) for well-known public services.  Identity OAuth is a
// sensitive direct-connection path, so the range is never accepted globally:
// only exact, built-in public origins may use it.  URL validation in the
// gateway still requires HTTPS, strips credentials/fragments, pins the
// resolved addresses, and disables redirects.
const TRUSTED_IDENTITY_BENCHMARKING_DNS_HOSTS: &[&str] = &[
    "accounts.google.com",
    "auth.openai.com",
    "claude.ai",
    "connect.linux.do",
    "connect.linuxdo.org",
    "oauth2.googleapis.com",
    "platform.claude.com",
];

/// How an identity OAuth request is allowed to reach the network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityOAuthRoute {
    Direct,
}

/// Decide the route for an identity OAuth request.
///
/// Identity OAuth never uses a proxy: a `DirectOnly` policy with a configured
/// proxy is an error, and every other enabled proxy snapshot fails closed
/// rather than silently degrading to a direct request.
pub fn identity_oauth_route(
    policy: OAuthNetworkPolicy,
    proxy: Option<&ProxySnapshot>,
) -> Result<IdentityOAuthRoute, OAuthError> {
    let Some(proxy) = proxy.filter(|proxy| proxy.enabled != Some(false)) else {
        return Ok(IdentityOAuthRoute::Direct);
    };

    if policy == OAuthNetworkPolicy::DirectOnly {
        return Err(OAuthError::transport(
            "identity OAuth direct-only transport cannot use a proxy",
        ));
    }

    let has_proxy_url = proxy
        .url
        .as_deref()
        .map(str::trim)
        .is_some_and(|value| !value.is_empty());
    if has_proxy_url {
        return Err(OAuthError::transport(
            "identity OAuth HTTP/SOCKS proxies are disabled; use direct transport",
        ));
    }

    Err(OAuthError::transport(
        "identity OAuth cannot use a configured proxy; use direct transport",
    ))
}

/// Whether `url` is an exact, built-in public origin that may resolve into the
/// RFC 2544 benchmarking range.
pub fn identity_oauth_origin_allows_benchmarking_dns(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url.host_str().is_some_and(|host| {
            let host = host.trim_end_matches('.');
            TRUSTED_IDENTITY_BENCHMARKING_DNS_HOSTS
                .iter()
                .any(|trusted| trusted.eq_ignore_ascii_case(host))
        })
}

/// Identity OAuth requests never follow redirects.
pub fn identity_oauth_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::none()
}

/// Shape the outbound header map, dropping the internal redirect-control header
/// and filling in `content_type` when the caller did not set one.
pub fn identity_oauth_headers(
    headers: &BTreeMap<String, String>,
    content_type: Option<&str>,
) -> Result<HeaderMap, OAuthError> {
    let mut result = HeaderMap::new();
    for (name, value) in headers {
        if name.eq_ignore_ascii_case(EXECUTION_REQUEST_FOLLOW_REDIRECTS_HEADER) {
            continue;
        }
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| OAuthError::transport("identity OAuth request has an invalid header"))?;
        let value = HeaderValue::from_str(value)
            .map_err(|_| OAuthError::transport("identity OAuth request has an invalid header"))?;
        result.insert(name, value);
    }
    if !result.contains_key(CONTENT_TYPE) {
        if let Some(content_type) = content_type {
            let value = HeaderValue::from_str(content_type).map_err(|_| {
                OAuthError::transport("identity OAuth request has an invalid content type")
            })?;
            result.insert(CONTENT_TYPE, value);
        }
    }
    Ok(result)
}

/// The error returned when a response body exceeds
/// [`OAUTH_RESPONSE_BODY_LIMIT_BYTES`].
pub fn oauth_response_too_large() -> OAuthError {
    OAuthError::transport(format!(
        "OAuth response body exceeds {OAUTH_RESPONSE_BODY_LIMIT_BYTES} bytes"
    ))
}

/// Decode a gzip/deflate response body, refusing to expand past `limit_bytes`.
///
/// Returns `Ok(None)` when the body is not in a compressed encoding this
/// helper understands, so the caller can use the bytes as-is.
pub fn decode_response_bytes_with_limit(
    bytes: &[u8],
    content_encoding: Option<&str>,
    limit_bytes: usize,
) -> Result<Option<Vec<u8>>, OAuthError> {
    match content_encoding
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("gzip") => {
            let mut decoder = GzDecoder::new(bytes);
            read_oauth_response_decoder(&mut decoder, limit_bytes).map(Some)
        }
        Some("deflate") => {
            let mut decoder = DeflateDecoder::new(bytes);
            read_oauth_response_decoder(&mut decoder, limit_bytes).map(Some)
        }
        _ => Ok(None),
    }
}

fn read_oauth_response_decoder(
    decoder: &mut impl Read,
    limit_bytes: usize,
) -> Result<Vec<u8>, OAuthError> {
    let read_limit = u64::try_from(limit_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut limited = decoder.take(read_limit);
    let mut out = Vec::new();
    limited
        .read_to_end(&mut out)
        .map_err(|_| OAuthError::transport("OAuth response body decompression failed"))?;
    if out.len() > limit_bytes {
        return Err(oauth_response_too_large());
    }
    Ok(out)
}
