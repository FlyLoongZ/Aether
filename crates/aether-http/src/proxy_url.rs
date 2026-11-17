//! 出站代理 URL 的唯一校验入口，以及 `socks5` → `socks5h` 的改写。
//!
//! 代理配置只允许是一个「源点」：scheme 限定为 http/https/socks5/socks5h、host 非空、
//! path 为空或 `/`、无 query 与 fragment。四项子句原先在网关传输与系统管理两侧各存一份
//! 逐字相同的副本，任一处单独改动都会让两侧对同一份配置给出不同结论，故合并到这里。
//!
//! `socks5://` 在网关里是危险的歧义：HTTP 客户端按「本地解析目标域名」理解，而
//! `socks5h://` 把解析交给代理。本地解析会绕过执行侧的 DNS 防护，可能把重绑定域名解析成
//! 内网地址。因此保留既有的 `socks5` 配置写法，但在运行时一律提升为远端解析语义。
//!
//! URL 中的用户名口令是**允许**的：校验发生在配置值拼好认证信息之后，不在这里做凭据检查。

use std::fmt;

use url::Url;

/// 通过四项校验的代理 URL。
///
/// 只有 [`parse_proxy_url`] 能构造它，持有者无需重复校验；内部保留 `url::Url`，因为调用点
/// 要把它原样交给 HTTP 客户端。
#[derive(Clone, Debug)]
pub struct ProxyUrl(Url);

impl ProxyUrl {
    /// 底层 URL。
    ///
    /// 序列化结果可能与配置原文不同：`url` 会补出尾随 `/`、并对用户名口令做百分号编码。
    pub fn as_url(&self) -> &Url {
        &self.0
    }

    /// 取出底层 URL。
    pub fn into_url(self) -> Url {
        self.0
    }
}

impl fmt::Display for ProxyUrl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

/// [`parse_proxy_url`] 的拒绝理由。
///
/// 各变体刻意不带原文：代理 URL 可以含用户名口令，把被拒绝的片段回显进错误会让凭据在
/// 日志与遥测里再散播一次。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyUrlError {
    /// 连 URL 都不是，四项子句无从生效。
    Malformed,
    /// scheme 不在 http/https/socks5/socks5h 之列。
    UnsupportedScheme,
    /// 没有 host。
    MissingHost,
    /// path 既不是空，也不是 `/`。
    NonEmptyPath,
    /// 带 query 或 fragment。
    QueryOrFragment,
}

impl fmt::Display for ProxyUrlError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            Self::Malformed => "proxy URL is not a valid URL",
            Self::UnsupportedScheme => "proxy URL scheme must be http, https, socks5 or socks5h",
            Self::MissingHost => "proxy URL must include a host",
            Self::NonEmptyPath => "proxy URL must not include a path",
            Self::QueryOrFragment => "proxy URL must not include a query or fragment",
        };
        formatter.write_str(reason)
    }
}

impl std::error::Error for ProxyUrlError {}

/// 校验代理 URL 的源点形态。
pub fn parse_proxy_url(raw_url: &str) -> Result<ProxyUrl, ProxyUrlError> {
    let parsed = Url::parse(raw_url).map_err(|_| ProxyUrlError::Malformed)?;
    if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h") {
        return Err(ProxyUrlError::UnsupportedScheme);
    }
    if parsed.host_str().is_none() {
        return Err(ProxyUrlError::MissingHost);
    }
    if !matches!(parsed.path(), "" | "/") {
        return Err(ProxyUrlError::NonEmptyPath);
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(ProxyUrlError::QueryOrFragment);
    }
    Ok(ProxyUrl(parsed))
}

/// 校验并改写代理 URL，返回可以交给 HTTP 客户端的文本。
///
/// 只有 `socks5` 会被改写成 `socks5h`；HTTP/HTTPS 与已经是 `socks5h` 的输入原样重新序列化。
pub fn normalize_proxy_url(raw_url: &str) -> Result<String, ProxyUrlError> {
    let mut parsed = parse_proxy_url(raw_url)?.into_url();
    if parsed.scheme().eq_ignore_ascii_case("socks5") {
        // 不可达分支：`url` 拒绝在 special 与非 special scheme 之间改写，而四种子句里
        // http/https 本就是 special、socks5/socks5h 都不是，两者之间改写不会失败。
        parsed
            .set_scheme("socks5h")
            .map_err(|()| ProxyUrlError::UnsupportedScheme)?;
    }
    Ok(parsed.to_string())
}

#[cfg(test)]
mod tests {
    use super::{normalize_proxy_url, parse_proxy_url, ProxyUrlError};

    #[test]
    fn only_a_proxy_origin_is_accepted() {
        for (rejected, expected) in [
            ("not a proxy url", ProxyUrlError::Malformed),
            (
                "ftp://proxy.example.test:2121",
                ProxyUrlError::UnsupportedScheme,
            ),
            // `socks5://` 有 authority 但 host 为空；`url` 把空 host 折成 `None`。
            ("socks5://", ProxyUrlError::MissingHost),
            // 无 authority 的写法同样没有 host。
            ("socks5:proxy.example.test:1080", ProxyUrlError::MissingHost),
            (
                "http://proxy.example.test:8080/path",
                ProxyUrlError::NonEmptyPath,
            ),
            (
                "http://proxy.example.test:8080?token=secret",
                ProxyUrlError::QueryOrFragment,
            ),
            (
                "http://proxy.example.test:8080#fragment",
                ProxyUrlError::QueryOrFragment,
            ),
        ] {
            assert_eq!(
                parse_proxy_url(rejected).err(),
                Some(expected),
                "{rejected} should be rejected for exactly this reason"
            );
        }
    }

    #[test]
    fn a_proxy_origin_passes_validation() {
        for accepted in [
            "http://proxy.example.test:8080",
            "http://proxy.example.test:8080/",
            "https://proxy.example.test:8443",
            "socks5://proxy.example.test:1080",
            "socks5h://proxy.example.test:1080",
        ] {
            assert!(
                parse_proxy_url(accepted).is_ok(),
                "{accepted} should be accepted"
            );
        }
    }

    #[test]
    fn socks5_is_rewritten_to_remote_dns_resolution() {
        assert_eq!(
            normalize_proxy_url("socks5://proxy.example:1080").as_deref(),
            Ok("socks5h://proxy.example:1080")
        );
        assert_eq!(
            normalize_proxy_url("socks5h://proxy.example:1080").as_deref(),
            Ok("socks5h://proxy.example:1080")
        );
        assert_eq!(
            normalize_proxy_url("http://proxy.example:8080").as_deref(),
            Ok("http://proxy.example:8080/")
        );
    }

    /// 凭据在 URL 里是被接受的：调用点在此之前已经把代理节点的用户名口令拼了进去。
    #[test]
    fn credentials_in_the_proxy_url_survive_the_rewrite() {
        assert_eq!(
            normalize_proxy_url("socks5://alice:secret@proxy.example:1080").as_deref(),
            Ok("socks5h://alice:secret@proxy.example:1080")
        );
    }

    #[test]
    fn normalization_reports_the_same_rejection_as_validation() {
        assert_eq!(
            normalize_proxy_url("http://proxy.example.test:8080/path").err(),
            Some(ProxyUrlError::NonEmptyPath)
        );
    }
}
