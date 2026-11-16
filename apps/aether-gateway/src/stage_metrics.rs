//! Stage timing registry.
//!
//! The counters, the histograms and the report-context trace live in
//! `aether_runtime_state::stage_metrics`: they name no gateway type, and the
//! upstream transport crate needs them too. Re-exported here so the ~160
//! `crate::stage_metrics::…` call sites keep their name.

pub(crate) use aether_runtime_state::stage_metrics::*;
