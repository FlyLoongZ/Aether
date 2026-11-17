//! Bounded DNS resolver shared by `reqwest`-based upstream clients.
//!
//! [`crate::lookup_host_with_limits`] is the single bounded lookup primitive; this module
//! layers the `reqwest` trait implementation on top of it so every HTTP consumer resolves
//! upstream names with the same timeout and answer-count policy instead of the unbounded
//! resolver built into `reqwest`.
//!
//! This resolver deliberately does **not** filter private, loopback, link-local or RFC 2544
//! benchmarking addresses. Transparent DNS proxies (the "Fake-IP" mode used by local proxy
//! clients) answer public upstream names with synthetic addresses, so a resolver-level block
//! would break legitimate traffic. Address policy belongs to the URL layer
//! (`validate_execution_upstream_url` in the gateway) and to the caller that builds the request.
//!
//! The `wreq` half of the same policy stays in the gateway, because `wreq` pulls BoringSSL's C++
//! bindings (`btls`/`bindgen`/`clang-sys`) into the build graph and this crate is a transitive
//! dependency of every workspace service.

use std::net::SocketAddr;

use crate::dns::{lookup_host_with_limits, DEFAULT_DNS_LOOKUP_TIMEOUT};

/// Reject DNS answers that would leave the client with nothing to connect to.
///
/// An empty answer set is a resolution failure even though the system resolver
/// reports it as a successful (but empty) lookup.  Every other answer is passed
/// through untouched; see the module docs for why no address classification
/// happens here.
pub fn validate_resolved_execution_addresses(
    addresses: Vec<SocketAddr>,
) -> Result<Vec<SocketAddr>, std::io::Error> {
    if addresses.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "upstream DNS resolution returned no addresses",
        ));
    }
    Ok(addresses)
}

/// Resolve `host` through the bounded lookup, using the default resolver port.
pub async fn resolve_execution_dns_addresses(
    host: &str,
) -> Result<Vec<SocketAddr>, std::io::Error> {
    resolve_execution_target_addresses(host, 0).await
}

/// Resolve `host:port` through the bounded lookup and reject empty answers.
pub async fn resolve_execution_target_addresses(
    host: &str,
    port: u16,
) -> Result<Vec<SocketAddr>, std::io::Error> {
    let addresses = lookup_host_with_limits(host, port, DEFAULT_DNS_LOOKUP_TIMEOUT).await?;
    validate_resolved_execution_addresses(addresses)
}

/// Resolver installed on upstream `reqwest` clients.
///
/// The upstream transport re-exports this as
/// `aether_gateway_upstream_transport::transport::ExecutionSafeDnsResolver`; the
/// `wreq` resolver is a separate gateway-local type because of the dependency
/// constraint described in the module docs.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExecutionSafeDnsResolver;

impl reqwest::dns::Resolve for ExecutionSafeDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addresses = resolve_execution_dns_addresses(&host)
                .await
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)?;
            Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use super::{
        resolve_execution_target_addresses, validate_resolved_execution_addresses,
        ExecutionSafeDnsResolver,
    };

    fn provider_answers() -> Vec<SocketAddr> {
        vec![
            "198.18.78.41:443".parse().unwrap(),
            "10.0.0.8:443".parse().unwrap(),
            "127.0.0.1:443".parse().unwrap(),
            "169.254.169.254:443".parse().unwrap(),
            "[fd00::1]:443".parse().unwrap(),
            "93.184.216.34:443".parse().unwrap(),
        ]
    }

    #[test]
    fn execution_dns_answers_allow_private_and_fake_ip_provider_addresses() {
        let addresses = provider_answers();
        assert_eq!(
            validate_resolved_execution_addresses(addresses.clone())
                .expect("provider DNS answers should pass through"),
            addresses
        );
    }

    #[test]
    fn execution_dns_rejects_empty_answers() {
        assert_eq!(
            validate_resolved_execution_addresses(Vec::new())
                .expect_err("empty DNS answers must fail")
                .kind(),
            std::io::ErrorKind::NotFound
        );
    }

    #[tokio::test]
    async fn execution_dns_resolves_literal_ipv6_provider_targets() {
        for (host, expected) in [("[::1]", "[::1]:8443"), ("[fd00::1]", "[fd00::1]:8443")] {
            let addresses = resolve_execution_target_addresses(host, 8443)
                .await
                .expect("literal IPv6 provider addresses should resolve without DNS");
            assert_eq!(addresses, vec![expected.parse::<SocketAddr>().unwrap()]);
        }
    }

    #[tokio::test]
    async fn execution_reqwest_dns_resolver_preserves_provider_fake_ip_answers() {
        for host in ["198.18.78.41", "198.19.1.2"] {
            let expected = vec![format!("{host}:0").parse::<SocketAddr>().unwrap()];
            let addresses =
                reqwest::dns::Resolve::resolve(&ExecutionSafeDnsResolver, host.parse().unwrap())
                    .await
                    .expect("HTTP provider DNS must accept Fake-IP answers")
                    .collect::<Vec<_>>();
            assert_eq!(addresses, expected);
        }
    }
}
