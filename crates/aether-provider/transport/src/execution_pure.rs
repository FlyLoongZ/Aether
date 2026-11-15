//! Pure execution helpers for the direct upstream execution path.
//!
//! This module is the functional core of that path: scoped response-body limits, timeout
//! policy resolution, transport-profile classification, request and response header
//! shaping, bounded diagnostic sanitizers, and simple JSON/base64 size arithmetic.
//!
//! Everything here must stay **non-`async`** and **state-free**: no `AppState`, no
//! admission permits, no metrics, no environment reads, no sockets and no filesystem
//! access. Helpers only take configuration values (contract types, header maps, strings,
//! durations) and return values, so they can be tested in isolation. The imperative shell
//! that performs I/O, owns the client caches and drives the stream pump stays in the
//! gateway crate.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::IpAddr;
use std::time::Duration;

use aether_contracts::{
    ExecutionPlan, ExecutionResponseBodyMode, ResolvedTransportProfile,
    EXECUTION_RESPONSE_BODY_MODE_HEADER, TRANSPORT_BACKEND_BROWSER_WREQ,
    TRANSPORT_HTTP_MODE_H2C_PRIOR_KNOWLEDGE, TRANSPORT_HTTP_MODE_HTTP1_ONLY,
};
use aether_http::is_private_or_reserved_ip;
use http::HeaderMap;
use serde_json::Value;

/// Upper bound for any sanitized upstream error detail that crosses a trust
/// boundary (logs, usage records, scheduler records).
pub const MAX_UPSTREAM_ERROR_DETAIL_BYTES: usize = 2_048;

/// Default first-byte timeout for streamed upstream responses.
pub const DEFAULT_STREAM_FIRST_BYTE_TIMEOUT_MS: u64 = 30_000;

/// Execution header carrying a scoped upstream response-body limit.
pub const EXECUTION_RESPONSE_BODY_LIMIT_HEADER: &str =
    "x-aether-execution-response-body-limit-bytes";
/// Default scoped upstream response-body limit.
pub const DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES: usize = 8 * 1024 * 1024;
/// Smallest scoped upstream response-body limit we accept.
pub const MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES: usize = 64 * 1024;
/// Largest scoped upstream response-body limit we accept.
pub const MAX_SCOPED_RESPONSE_BODY_LIMIT_BYTES: usize = 64 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Bounded diagnostic sanitizers
// ---------------------------------------------------------------------------

pub fn sanitize_upstream_request_error_detail(
    detail: &str,
    upstream_url: &str,
) -> (String, String) {
    let sanitized_url = sanitize_upstream_url_text(upstream_url);
    (detail.replace(upstream_url, &sanitized_url), sanitized_url)
}

pub fn sanitize_upstream_url_text(upstream_url: &str) -> String {
    if let Ok(mut parsed_url) = url::Url::parse(upstream_url) {
        // URL userinfo can contain proxy or upstream credentials. reqwest's
        // error chain may include the original URL, so remove it alongside
        // query and fragment data before the error crosses a trust boundary.
        let _ = parsed_url.set_username("");
        let _ = parsed_url.set_password(None);
        parsed_url.set_query(None);
        parsed_url.set_fragment(None);
        let private_literal = match parsed_url.host() {
            Some(url::Host::Ipv4(address)) => is_private_or_reserved_ip(IpAddr::V4(address)),
            Some(url::Host::Ipv6(address)) => is_private_or_reserved_ip(IpAddr::V6(address)),
            _ => false,
        };
        if private_literal {
            let _ = parsed_url.set_host(Some("redacted.invalid"));
        }
        return parsed_url.to_string();
    }

    let suffix_offset = upstream_url
        .char_indices()
        .find_map(|(offset, character)| matches!(character, '?' | '#').then_some(offset))
        .unwrap_or(upstream_url.len());
    let mut sanitized = upstream_url[..suffix_offset].to_string();
    // Keep malformed URL diagnostics useful without carrying userinfo across
    // the boundary.  All indices here are ASCII delimiters discovered in a
    // UTF-8 string, so the range boundaries remain valid.
    if let Some(scheme_end) = sanitized.find("://") {
        let authority_end = sanitized[scheme_end + 3..]
            .find('/')
            .map(|offset| scheme_end + 3 + offset)
            .unwrap_or(sanitized.len());
        if let Some(at) = sanitized[scheme_end + 3..authority_end].rfind('@') {
            let at = scheme_end + 3 + at;
            sanitized.replace_range(scheme_end + 3..=at, "");
        }
    }
    sanitized
}

pub fn sanitize_error_detail(detail: &str) -> String {
    let mut sanitized = String::with_capacity(detail.len().min(MAX_UPSTREAM_ERROR_DETAIL_BYTES));
    for (index, token) in detail.split_whitespace().enumerate() {
        if index > 0 {
            sanitized.push(' ');
        }
        sanitized.push_str(&sanitize_error_token(token));
    }
    if sanitized.len() > MAX_UPSTREAM_ERROR_DETAIL_BYTES {
        let mut end = MAX_UPSTREAM_ERROR_DETAIL_BYTES;
        while !sanitized.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        sanitized.truncate(end);
        sanitized.push_str("...");
    }
    sanitized
}

pub fn sanitize_error_token(token: &str) -> String {
    let Some(scheme_offset) = token.find("://") else {
        return token.to_string();
    };
    let mut start = scheme_offset;
    while start > 0 {
        let previous = token[..start]
            .chars()
            .next_back()
            .expect("non-empty URL prefix should contain a character");
        if matches!(
            previous,
            '(' | '[' | '{' | '"' | '\'' | '=' | ';' | ',' | ':'
        ) {
            break;
        }
        start -= previous.len_utf8();
    }
    let mut end = token.len();
    while end > start {
        let last = token.as_bytes()[end - 1] as char;
        if matches!(last, ')' | ']' | '}' | '"' | '\'' | ',' | ';') {
            end -= 1;
        } else {
            break;
        }
    }
    let candidate = &token[start..end];
    let Ok(parsed) = url::Url::parse(candidate) else {
        return token.to_string();
    };
    let sanitized = sanitize_upstream_url_text(parsed.as_str());
    let mut result = String::with_capacity(token.len());
    result.push_str(&token[..start]);
    result.push_str(&sanitized);
    result.push_str(&token[end..]);
    result
}

// ---------------------------------------------------------------------------
// Timeout policy
// ---------------------------------------------------------------------------

pub fn resolve_stream_first_byte_timeout_for_request(
    is_stream: bool,
    timeouts: Option<&aether_contracts::ExecutionTimeouts>,
) -> Option<Duration> {
    if !is_stream {
        return None;
    }
    let timeout_ms = timeouts
        .and_then(|timeouts| timeouts.first_byte_ms)
        .unwrap_or(DEFAULT_STREAM_FIRST_BYTE_TIMEOUT_MS);
    Some(Duration::from_millis(timeout_ms.max(1)))
}

pub fn resolve_stream_first_byte_timeout(plan: &ExecutionPlan) -> Option<Duration> {
    resolve_stream_first_byte_timeout_for_request(plan.stream, plan.timeouts.as_ref())
}

pub fn non_stream_total_timeout_message(timeout: Duration) -> String {
    format!(
        "provider non-stream request total timeout after {} ms",
        timeout.as_millis()
    )
}

pub fn stream_first_byte_timeout_message(timeout: Duration) -> String {
    format!(
        "provider stream first byte timeout after {} ms",
        timeout.as_millis()
    )
}

// ---------------------------------------------------------------------------
// Scoped upstream response-body limits
// ---------------------------------------------------------------------------

pub fn with_upstream_response_body_limit(
    plan: &ExecutionPlan,
    limit_bytes: usize,
) -> ExecutionPlan {
    let mut bounded_plan = plan.clone();
    apply_upstream_response_body_limit(&mut bounded_plan, limit_bytes);
    bounded_plan
}

pub fn apply_upstream_response_body_limit(plan: &mut ExecutionPlan, limit_bytes: usize) {
    plan.headers
        .retain(|name, _| !name.eq_ignore_ascii_case(EXECUTION_RESPONSE_BODY_LIMIT_HEADER));
    plan.headers.insert(
        EXECUTION_RESPONSE_BODY_LIMIT_HEADER.to_string(),
        normalize_scoped_response_body_limit(limit_bytes)
            .unwrap_or(DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES)
            .to_string(),
    );
}

pub fn effective_response_body_limit_bytes(
    raw_scoped_limit: Option<&str>,
    global_limit: usize,
) -> usize {
    let Some(raw_scoped_limit) = raw_scoped_limit else {
        return global_limit;
    };
    parse_scoped_response_body_limit(raw_scoped_limit)
        .unwrap_or(DEFAULT_SCOPED_RESPONSE_BODY_LIMIT_BYTES)
        .min(global_limit)
}

pub fn parse_scoped_response_body_limit(value: &str) -> Option<usize> {
    let raw_limit = value.trim().parse::<u64>().ok()?;
    usize::try_from(raw_limit)
        .ok()
        .and_then(normalize_scoped_response_body_limit)
}

pub fn normalize_scoped_response_body_limit(limit_bytes: usize) -> Option<usize> {
    (limit_bytes > 0).then_some(limit_bytes.clamp(
        MIN_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
        MAX_SCOPED_RESPONSE_BODY_LIMIT_BYTES,
    ))
}

// ---------------------------------------------------------------------------
// Bounded base64/JSON size arithmetic
// ---------------------------------------------------------------------------

/// Return the maximum base64 text length that can decode to at most
/// `decoded_limit` bytes.  This is intentionally checked before invoking the
/// base64 decoder, whose allocation is based on the input text length.
pub fn maximum_base64_len_for_decoded_limit(decoded_limit: usize) -> usize {
    decoded_limit
        .checked_add(2)
        .and_then(|value| value.checked_div(3))
        .and_then(|value| value.checked_mul(4))
        .unwrap_or(usize::MAX)
}

struct JsonSerializedSizeLimiter {
    remaining: usize,
}

impl Write for JsonSerializedSizeLimiter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(std::io::Error::other("serialized JSON exceeds limit"));
        }
        self.remaining -= bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn json_value_fits_serialized_limit(value: &Value, limit_bytes: usize) -> bool {
    serde_json::to_writer(
        JsonSerializedSizeLimiter {
            remaining: limit_bytes,
        },
        value,
    )
    .is_ok()
}

// ---------------------------------------------------------------------------
// Response body classification
// ---------------------------------------------------------------------------

pub fn response_body_is_json(headers: &BTreeMap<String, String>, body_bytes: &[u8]) -> bool {
    let content_type = headers
        .get("content-type")
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    if content_type.contains("json") {
        return true;
    }

    serde_json::from_slice::<Value>(body_bytes).is_ok()
}

pub fn response_headers_indicate_sse(headers: &BTreeMap<String, String>) -> bool {
    headers
        .get("content-type")
        .is_some_and(|value| value.to_ascii_lowercase().contains("text/event-stream"))
}

pub fn rewrite_headers_for_bridged_sse_response(
    headers: &BTreeMap<String, String>,
    body_len: usize,
) -> BTreeMap<String, String> {
    let mut rewritten = headers.clone();
    rewritten.remove("content-encoding");
    rewritten.insert("content-type".to_string(), "text/event-stream".to_string());
    rewritten.insert("content-length".to_string(), body_len.to_string());
    rewritten
}

pub fn execution_response_body_mode(plan: &ExecutionPlan) -> ExecutionResponseBodyMode {
    if plan.stream
        || plan.body.body_bytes_b64.is_none()
        || !plan
            .client_api_format
            .trim()
            .eq_ignore_ascii_case(plan.provider_api_format.trim())
    {
        return ExecutionResponseBodyMode::StructuredJson;
    }

    ExecutionResponseBodyMode::from_header_value(execution_transport_header_value(
        &plan.headers,
        EXECUTION_RESPONSE_BODY_MODE_HEADER,
    ))
}

// ---------------------------------------------------------------------------
// Request/response header shaping
// ---------------------------------------------------------------------------

pub fn execution_transport_header_value<'a>(
    headers: &'a BTreeMap<String, String>,
    target: &str,
) -> Option<&'a str> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(target))
        .map(|(_, value)| value.as_str())
}

pub fn parse_execution_transport_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub fn header_map_to_string_map(headers: &HeaderMap) -> BTreeMap<String, String> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.as_str().to_string(), value.to_string()))
        })
        .collect()
}

pub fn is_hop_by_hop_header(name: &str) -> bool {
    matches!(
        name,
        "host"
            | "content-length"
            | "connection"
            | "upgrade"
            | "keep-alive"
            | "proxy-authorization"
            | "proxy-connection"
            | "te"
            | "trailer"
            | "transfer-encoding"
    )
}

// ---------------------------------------------------------------------------
// Transport profile classification
// ---------------------------------------------------------------------------

pub fn transport_profile_uses_browser_wreq(
    transport_profile: Option<&ResolvedTransportProfile>,
) -> bool {
    transport_profile
        .map(|profile| {
            profile
                .backend
                .trim()
                .eq_ignore_ascii_case(TRANSPORT_BACKEND_BROWSER_WREQ)
        })
        .unwrap_or(false)
}

pub fn browser_transport_profile_name(profile: &ResolvedTransportProfile) -> String {
    profile
        .extra
        .as_ref()
        .and_then(|value| {
            value
                .get("browser_profile")
                .or_else(|| value.get("impersonate"))
                .and_then(Value::as_str)
        })
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            profile
                .profile_id
                .trim()
                .is_empty()
                .then_some("chrome136".to_string())
                .or_else(|| Some(profile.profile_id.trim().to_string()))
        })
        .unwrap_or_else(|| "chrome136".to_string())
}

pub fn normalize_browser_profile_name(value: String) -> String {
    value
        .trim()
        .to_ascii_lowercase()
        .replace(['_', '-', ' '], "")
}

pub fn transport_profile_http1_only(transport_profile: Option<&ResolvedTransportProfile>) -> bool {
    transport_profile
        .map(|profile| {
            profile
                .http_mode
                .trim()
                .eq_ignore_ascii_case(TRANSPORT_HTTP_MODE_HTTP1_ONLY)
        })
        .unwrap_or(false)
}

pub fn transport_profile_h2c_prior_knowledge(
    transport_profile: Option<&ResolvedTransportProfile>,
) -> bool {
    transport_profile
        .map(|profile| {
            profile
                .http_mode
                .trim()
                .eq_ignore_ascii_case(TRANSPORT_HTTP_MODE_H2C_PRIOR_KNOWLEDGE)
        })
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Origin comparison
// ---------------------------------------------------------------------------

pub fn reqwest_urls_have_same_origin(previous: &url::Url, next: &url::Url) -> bool {
    previous.scheme().eq_ignore_ascii_case(next.scheme())
        && previous
            .host_str()
            .zip(next.host_str())
            .is_some_and(|(previous, next)| previous.eq_ignore_ascii_case(next))
        && previous.port_or_known_default() == next.port_or_known_default()
}

pub fn http_uris_have_same_origin(previous: &http::Uri, next: &http::Uri) -> bool {
    previous
        .scheme_str()
        .zip(next.scheme_str())
        .is_some_and(|(previous, next)| previous.eq_ignore_ascii_case(next))
        && previous
            .host()
            .zip(next.host())
            .is_some_and(|(previous, next)| previous.eq_ignore_ascii_case(next))
        && http_uri_effective_port(previous) == http_uri_effective_port(next)
}

pub fn http_uri_effective_port(uri: &http::Uri) -> Option<u16> {
    uri.port_u16().or_else(|| {
        let scheme = uri.scheme_str()?;
        if scheme.eq_ignore_ascii_case("http") {
            Some(80)
        } else if scheme.eq_ignore_ascii_case("https") {
            Some(443)
        } else {
            None
        }
    })
}
