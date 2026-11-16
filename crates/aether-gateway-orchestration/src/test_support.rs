//! The seams the gateway's own suite needs from this crate.
//!
//! `effects/tests.rs` stayed in the app: it drives a real `AppState`, a real
//! `ManagedRedisServer` and the process's in-memory catalog stores, none of which
//! exist below the binary. The cases it needs reach helpers that are private to
//! [`crate::effects`] on purpose, so those are re-exported here instead of
//! widening the production API.
//!
//! Gated `#[cfg(any(test, feature = "testkit"))]` like the rest of the
//! workspace's fixtures: nothing here is reachable from a release build.

pub use crate::effects::{
    execution_plan_bearer_matches_transport, pool_score_feedback_gate_allows,
    pool_score_hard_state_for_status, resolve_pool_feedback_context, PoolFeedbackContext,
    ProviderKeyEffectLockPool, ProviderKeyEffectLockPoolState, POOL_SCORE_FEEDBACK_GATE,
};
pub use crate::report_effects::sync_codex_quota_from_response_headers;
