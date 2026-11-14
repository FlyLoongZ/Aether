//! Scheduler runtime port.
//!
//! The trait lives in `aether_scheduler_core`; the gateway implements it for
//! `AppState` (see `state::integrations`). Re-exported here so the rest of the
//! gateway keeps using `crate::scheduler::state::SchedulerRuntimeState`.

pub(crate) use aether_scheduler_core::SchedulerRuntimeState;
