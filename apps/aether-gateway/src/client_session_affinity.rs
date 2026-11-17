//! Re-export of the client-session scope chain in `aether-scheduler-core`.
//!
//! "Which session is this request part of" is a scheduling question: the answer
//! is compared against the affinity target the scheduler holds, and it must be
//! the same answer the request-report context round-trips. Hence the scope chain
//! lives in `aether_scheduler_core::client_session_affinity`.
//!
//! Everything re-exported here is pure request interpretation, and none of it
//! needs `AppState`. A signal that does need gateway state belongs in the
//! caller.

pub(crate) use aether_scheduler_core::{
    client_session_affinity_from_api_request, client_session_affinity_from_parts,
};
