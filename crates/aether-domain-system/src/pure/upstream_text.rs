//! Two renderings of upstream/proxy failures this family needs.
//!
//! `format_upstream_request_error` re-exports
//! `aether_http::upstream_errors::upstream_error_summary`. `normalize_socks5_proxy_url`
//! is this family's name for `aether_http::normalize_proxy_url`, the shared
//! `socks5://` → `socks5h://` rewrite; the manual proxy connectivity probe is its only caller
//! here.
//! The probe's result is always projected through `proxy_nodes::sanitize_proxy_error` into
//! one of six fixed categories, and that projection never echoes its input, so the URL
//! sanitizer is not reproduced. **If the transport module's classification vocabulary
//! changes, `sanitize_proxy_error`'s table has to learn it too.**

/// A `reqwest` failure with the kind markers the probe classifier reads.
///
/// Same shape as the transport version minus the URL sanitizer: `[kind=connect]` plus
/// the cause chain. `sanitize_proxy_error` looks for the markers in this text.
pub(crate) use aether_http::upstream_errors::upstream_error_summary as format_upstream_request_error;

/// The `socks5://` → `socks5h://` rewrite, plus the origin validation around it. `socks5`
/// resolves the target name locally, which would bypass the gateway's private-address guard;
/// `socks5h` delegates it to the proxy. HTTP/HTTPS and already-remote `socks5h` URLs pass
/// through unchanged.
///
/// The rewrite and its four origin checks are `aether_http::normalize_proxy_url`, shared with
/// the gateway transport. This wrapper only keeps the parameter-less error the probe's one
/// call site matches on: the probe collapses every rejection into one fixed category
/// ("代理 URL 无效"), so [`aether_http::ProxyUrlError`]'s five reasons would be discarded
/// immediately.
pub(crate) fn normalize_socks5_proxy_url(raw_url: &str) -> Result<String, ()> {
    aether_http::normalize_proxy_url(raw_url).map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::normalize_socks5_proxy_url;

    #[test]
    fn socks5_is_rewritten_to_remote_dns_resolution() {
        assert_eq!(
            normalize_socks5_proxy_url("socks5://proxy.example:1080").as_deref(),
            Ok("socks5h://proxy.example:1080")
        );
        assert_eq!(
            normalize_socks5_proxy_url("socks5h://proxy.example:1080").as_deref(),
            Ok("socks5h://proxy.example:1080")
        );
        assert_eq!(
            normalize_socks5_proxy_url("http://proxy.example:8080").as_deref(),
            Ok("http://proxy.example:8080/")
        );
    }

    /// Credentials in the URL are deliberately *accepted*: the probe calls this
    /// after `proxy_url_with_auth` has put the node's username and password in.
    #[test]
    fn credentials_in_the_proxy_url_survive_the_rewrite() {
        let normalized = normalize_socks5_proxy_url("socks5://alice:secret@proxy.example:1080")
            .expect("an authenticated proxy origin is valid");
        assert!(normalized.starts_with("socks5h://alice:secret@proxy.example:1080"));
    }

    /// Every reason the shared validator has is the same rejection to the probe, which
    /// reports one fixed category rather than echoing the cause.
    #[test]
    fn only_a_proxy_origin_is_accepted() {
        for rejected in [
            "not a proxy url",
            "file:///tmp/proxy",
            "http://proxy.example:8080/path",
            "http://proxy.example:8080?token=secret",
            "socks://proxy.example:1080",
        ] {
            assert!(
                normalize_socks5_proxy_url(rejected).is_err(),
                "{rejected} should be rejected"
            );
        }
    }
}
