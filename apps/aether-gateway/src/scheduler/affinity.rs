//! Scheduler affinity policy context.
//!
//! Implementation lives in `aether_scheduler_core`; re-exported so the gateway
//! keeps using `crate::scheduler::affinity::…`.

pub(crate) use aether_scheduler_core::{
    insert_scheduler_affinity_policy_report_context_field,
    scheduler_affinity_policy_context_from_report_context, SCHEDULER_AFFINITY_POLICY_REPORT_FIELD,
    SCHEDULER_AFFINITY_TTL,
};
