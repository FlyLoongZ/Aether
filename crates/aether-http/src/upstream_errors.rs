//! The shared text of a `reqwest` failure.
//!
//! Two callers render upstream failures and both need the same two things: the
//! transport kind markers (`connect` / `timeout` / `redirect` / `body` /
//! `decode` / `request`) and the cause chain, de-duplicated. They differ in one
//! respect only — the gateway appends the *sanitized* request URL, the admin
//! proxy probe does not (its output is classified into a fixed category and
//! never echoed). So the shared part lives here and each caller appends what it
//! is allowed to say.

use std::error::Error as _;

/// Kind markers plus the cause chain, with no URL.
pub fn upstream_error_summary(err: &reqwest::Error) -> String {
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
