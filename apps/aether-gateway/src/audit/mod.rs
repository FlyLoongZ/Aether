//! Audit sinks.
//!
//! The admin audit writer and its event are in
//! `aether_gateway_handler_support::admin_audit`: they hold a process-global
//! writer and are driven by the response finalizer, which is in the same crate.
//! What stays here is the read side — the trace lookups are axum handlers over
//! `AppState`.

mod http;

// Only the users family's response assertions read the event back out of
// the response extensions.
#[cfg(test)]
pub(crate) use aether_gateway_handler_support::admin_audit::AdminAuditEvent;
pub(crate) use aether_gateway_handler_support::admin_audit::{
    attach_admin_audit_event, configure_global_audit_writer,
};
pub(crate) use http::get_auth_api_key_snapshot;
pub(crate) use http::get_decision_trace;
pub(crate) use http::get_request_candidate_trace;
