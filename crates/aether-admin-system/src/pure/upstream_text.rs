//! Two renderings of upstream/proxy failures the app still owns.
//!
//! `apps/aether-gateway/src/execution_runtime/transport.rs` owns both:
//! `format_upstream_request_error` (a `reqwest::Error` plus its cause chain, with
//! the request URL sanitized) and `normalize_execution_proxy_url` (the
//! `socks5://` → `socks5h://` rewrite that keeps target-name resolution on the
//! proxy side). They live in a 2,500-line transport module with routing, pools and
//! the DNS guard, so moving them is a transport refactor, not a handler move.
//!
//! They are copied here **narrowed to this family's one call site**: the manual
//! proxy connectivity probe, whose result is always projected through
//! `proxy_nodes::sanitize_proxy_error` into one of six fixed categories. That
//! projection never echoes its input, which is why the URL sanitizer is not
//! reproduced: the text below is only ever *classified*, never returned.
//!
//! **If either function's classification vocabulary changes in the transport
//! module, `sanitize_proxy_error`'s table here has to learn it too.**

use std::error::Error as _;

/// A `reqwest` failure with the kind markers the probe classifier reads.
///
/// Same shape as the transport version minus the URL sanitizer: `[kind=connect]`
/// plus the cause chain. `sanitize_proxy_error` looks for `timeout`, `connect`,
/// `dns`, `socket`, `unauthorized`, … in this text and answers a fixed category.
pub(crate) fn format_upstream_request_error(err: &reqwest::Error) -> String {
    let mut kinds = Vec::new();
    if err.is_connect() {
        kinds.push("connect");
    }
    if err.is_timeout() {
        kinds.push("timeout");
    }
    if err.is_redirect() {
        kinds.push("redirect");
    }
    if err.is_body() {
        kinds.push("body");
    }
    if err.is_decode() {
        kinds.push("decode");
    }
    if err.is_request() {
        kinds.push("request");
    }

    let mut detail = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !cause_text.is_empty() && !detail.contains(&cause_text) {
            detail.push_str(": ");
            detail.push_str(&cause_text);
        }
        source = cause.source();
    }

    if !kinds.is_empty() {
        detail.push_str(" [kind=");
        detail.push_str(&kinds.join(","));
        detail.push(']');
    }
    detail
}

/// The `socks5://` → `socks5h://` rewrite, plus the origin validation around it.
///
/// `socks5` resolves the target name locally, which would bypass the gateway's
/// private-address guard; `socks5h` delegates it to the proxy. HTTP/HTTPS and
/// already-remote `socks5h` URLs pass through unchanged. The only failure the
/// caller distinguishes is "not a proxy origin", so the error is `()`.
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
