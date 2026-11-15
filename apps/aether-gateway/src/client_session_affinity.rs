//! Re-export of the client-session scope chain in `aether-scheduler-core`.
//!
//! "Which session is this request part of" is a scheduling question: the answer
//! is compared against the affinity target the scheduler already holds, and it
//! must be the same answer the request-report context round-trips. The scope
//! chain therefore lives in `aether_scheduler_core::client_session_affinity`,
//! and this module exists only so `crate::client_session_affinity::…` call
//! sites keep their name.
//!
//! Everything re-exported here is pure request interpretation — a header map
//! and an already-parsed body in, an affinity out. Nothing that would need
//! `AppState` belongs in this file; if a future signal needs gateway state, it
//! belongs in the caller, not here.

pub(crate) use aether_scheduler_core::{
    client_session_affinity_from_api_request, client_session_affinity_from_parts,
    client_session_affinity_from_report_context_value,
    client_session_affinity_report_context_value, codex_session_id_from_request, value_at_map_path,
    value_at_path, CLIENT_SESSION_AFFINITY_REPORT_CONTEXT_FIELD,
};
