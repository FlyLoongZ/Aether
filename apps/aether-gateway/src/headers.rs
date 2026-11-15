//! Re-export of the request-header and request-body rules in `aether-http`.
//!
//! Trace id, request origin / trusted-proxy client IP resolution, control
//! header collection, JSON detection, and `Content-Encoding` body normalization
//! are HTTP-layer knowledge, not gateway knowledge: they are identical for any
//! Aether service. They now live in `aether_http::request_headers`, and this
//! module exists only so `crate::headers::…` call sites keep their name.
//!
//! The body-size ceilings and the provider response-header boundary come from
//! the same crate and are re-exported here for the same reason.

pub(crate) use aether_http::request_headers::*;

pub(crate) use aether_http::{
    max_internal_buffered_body_bytes, max_redacted_sync_response_body_bytes,
    max_request_body_bytes, should_skip_response_header,
};
