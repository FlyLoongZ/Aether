//! Two renderings of upstream/proxy failures this family needs.
//!
//! `format_upstream_request_error` re-exports
//! `aether_http::upstream_errors::upstream_error_summary`. `normalize_socks5_proxy_url` is
//! a local copy of the app's transport rewrite (`socks5://` → `socks5h://`), narrowed to
//! this family's one call site, the manual proxy connectivity probe.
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
pub(crate) fn normalize_socks5_proxy_url(raw_url: &str) -> Result<String, ()> {
    let mut parsed = url::Url::parse(raw_url).map_err(|_| ())?;
    if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h")
        || parsed.host_str().is_none()
        || !matches!(parsed.path(), "" | "/")
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(());
    }
    if parsed.scheme().eq_ignore_ascii_case("socks5") {
        parsed.set_scheme("socks5h").map_err(|_| ())?;
    }
    Ok(parsed.to_string())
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
