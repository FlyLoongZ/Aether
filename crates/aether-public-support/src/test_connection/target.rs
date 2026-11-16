//! The probe's target check.
//!
//! The same six refusals in the same order with the same four sentences as
//! `execution_runtime/transport.rs`'s `validate_execution_upstream_url`, which two
//! app modules still call. The one difference is the error type: the app answers an
//! `ExecutionRuntimeTransportError` variant whose `Display` is
//! `failed to execute upstream request: {detail}`, while the probe's only reader is
//! the `reason` field of its `provider_test_connection_target_rejected` log line.

use std::net::IpAddr;

use aether_http::is_private_or_reserved_ip;

/// Why the probe refused an upstream URL.
///
/// `Display` is the app's `UpstreamRequest` rendering, verbatim, so the log line
/// the rejection writes is unchanged.
#[derive(Debug)]
pub(super) struct TestConnectionTargetRejection(String);

impl std::fmt::Display for TestConnectionTargetRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "failed to execute upstream request: {}", self.0)
    }
}

pub(super) fn validate_test_connection_upstream_url(
    raw_url: &str,
) -> Result<url::Url, TestConnectionTargetRejection> {
    let url = url::Url::parse(raw_url)
        .map_err(|_| TestConnectionTargetRejection("invalid upstream URL".to_string()))?;
    if url.host().is_none() || !matches!(url.scheme(), "http" | "https") {
        return Err(TestConnectionTargetRejection(
            "upstream URL must use HTTP or HTTPS and include a host".to_string(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(TestConnectionTargetRejection(
            "upstream URL must not include credentials".to_string(),
        ));
    }
    if url.fragment().is_some() {
        return Err(TestConnectionTargetRejection(
            "upstream URL must not include a fragment".to_string(),
        ));
    }
    let literal_ip = match url.host() {
        Some(url::Host::Ipv4(address)) => Some(IpAddr::V4(address)),
        Some(url::Host::Ipv6(address)) => Some(IpAddr::V6(address)),
        _ => None,
    };
    if literal_ip.is_some_and(|ip| {
        is_private_or_reserved_ip(ip) && !(url.scheme() == "http" && ip.is_loopback())
    }) {
        return Err(TestConnectionTargetRejection(
            "upstream URL must not target a private or reserved address".to_string(),
        ));
    }
    Ok(url)
}
