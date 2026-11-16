//! Protocol header vocabulary shared across Aether services: the names, plus
//! the one read rule that has to agree with them.
//!
//! The names are wire protocol: a gateway, a transport and an admin reader must
//! agree on the exact spelling, or a request silently loses its correlation id
//! between hops. Crates re-export them instead of restating the literal.
//!
//! The constants are `&'static str` rather than `http::HeaderName` on purpose: a
//! name must stay usable where no typed header is built, such as a lowercased
//! `&str` comparison or a JSON object key, and `HeaderName::from_static` accepts
//! a `&'static str` for callers that do want a typed name.

/// Request/response header carrying the correlation id.
///
/// Read from inbound requests (a caller may supply one), written on every
/// outbound response, and stripped before a request leaves for a provider.
pub const TRACE_ID_HEADER: &str = "x-trace-id";

/// Correlation id minted by the hop that first saw the request. Distinct from
/// [`TRACE_ID_HEADER`]: a trace id spans the whole call graph, this one names a
/// request between two hops. An upstream provider's value stays visible in
/// stored diagnostics but is stripped before the next outbound call.
pub const REQUEST_ID_HEADER: &str = "x-request-id";

/// Read a single header as a trimmed, non-empty string.
///
/// `None` covers a missing header, a non-UTF-8 value and a blank value, so
/// callers never distinguish "absent" from "blank".
pub fn header_value_str(headers: &http::HeaderMap, key: &str) -> Option<String> {
    headers
        .get(key)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

/// Response header naming the execution path a request actually took.
///
/// Every response carries one, including fallback lanes, so clients and log
/// readers can tell "proxy passthrough" from "local execution runtime".
pub const EXECUTION_PATH_HEADER: &str = "x-aether-execution-path";

/// Response header naming the dependency that decided the outcome.
pub const DEPENDENCY_REASON_HEADER: &str = "x-aether-dependency-reason";

/// Response header naming why the local execution runtime was not used.
pub const LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER: &str =
    "x-aether-local-execution-runtime-miss-reason";

/// Response header carrying the control plane's route classification.
pub const CONTROL_ROUTE_CLASS_HEADER: &str = "x-aether-control-route-class";

/// Response header carrying the control plane's request id.
///
/// Distinct from [`REQUEST_ID_HEADER`]: that one names the hop, this one names
/// the control-plane request the decision was made for.
pub const CONTROL_REQUEST_ID_HEADER: &str = "x-aether-control-request-id";

/// Response header carrying the matched admin endpoint signature.
pub const CONTROL_ENDPOINT_SIGNATURE_HEADER: &str = "x-aether-control-endpoint-signature";
