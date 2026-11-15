//! Compatibility facade for request identifier formatting.
//!
//! The formatter is a pure string operation with no HTTP dependency, so it lives
//! in `aether-contracts`; this module only re-exports it under the path the
//! gateway has always used (`crate::log_ids::…`), keeping call sites untouched.

pub(crate) use aether_contracts::request_id::short_request_id;
