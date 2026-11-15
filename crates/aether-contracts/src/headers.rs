//! Protocol header vocabulary shared across Aether services: the names, plus
//! the one read rule that has to agree with them.
//!
//! The names are protocol vocabulary: a gateway, a transport, an admin reader,
//! and the tests of all three must agree on the exact spelling, or the same
//! request silently loses its correlation id between two hops. The vocabulary
//! therefore sits at the bottom of the dependency graph next to the other wire
//! contracts, and every crate re-exports it instead of restating the literal.
//!
//! The constants are `&'static str` rather than [`http::HeaderName`] on purpose:
//! a name should stay usable by callers that never build a typed header — a
//! lowercased `&str` comparison, a JSON object key, a CORS name list. Those
//! callers pay no conversion, and `HeaderName::from_static` takes a
//! `&'static str` for the ones that do want a typed name.
//!
//! Reading a header is the one operation every layer performs on this
//! vocabulary, so its exact rule — trimmed, non-empty, UTF-8 only — lives here
//! too. It needs `http` for the map type and nothing else, which keeps the crate
//! at the bottom of the graph while still letting the scheduler domain read
//! request headers without depending on the whole HTTP client crate.
//!
//! [`http::HeaderName`]: https://docs.rs/http/latest/http/header/struct.HeaderName.html

/// Request/response header carrying the correlation id.
///
/// It is read from inbound requests (a caller may supply one), written on every
/// outbound response by the access middleware, and stripped before a request
/// leaves for a provider, so it belongs with the shared wire vocabulary instead
/// of any single crate's constants file.
pub const TRACE_ID_HEADER: &str = "x-trace-id";

/// Correlation id minted by the hop that first saw the request.
///
/// Distinct from [`TRACE_ID_HEADER`]: a trace id spans the whole call graph,
/// while this one names a single request between two adjacent hops, which is
/// why an upstream provider's value is kept visible in stored diagnostics but
/// stripped before the next outbound call.
pub const REQUEST_ID_HEADER: &str = "x-request-id";

/// Read a single header as a trimmed, non-empty string.
///
/// Returns `None` for a missing header, a non-UTF-8 value, or a value that is
/// empty after trimming, so callers never have to distinguish "absent" from
/// "blank". The rule is deliberately blunt: a header blanked out by a client is
/// absent for every routing, affinity, and correlation decision downstream.
///
/// This lived in `aether_http::request_headers` until the scheduler needed to
/// read the same headers: the rule is a fact about the vocabulary, not about the
/// HTTP client, and `aether-contracts` is the lowest crate both callers share.
/// `aether_http::request_headers::header_value_str` re-exports it, so the HTTP
/// layer keeps presenting it from the module that interprets requests.
pub fn header_value_str(headers: &http::HeaderMap, key: &str) -> Option<String> {
    headers
        .get(key)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}
