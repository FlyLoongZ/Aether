//! The `effects` test seam.
//!
//! The effects suite stays in the app because it drives a real `AppState` and the
//! process's in-memory catalog stores, none of which exist below the binary. The module under test lives in
//! [`aether_gateway_orchestration::effects`], so this file only keeps the test
//! module's `use super::{…}` list resolving.
//!
//! Helpers that are deliberately private to the crate (`ProviderKeyEffectLockPool`,
//! `POOL_SCORE_FEEDBACK_GATE`, …) come from its `test_support` module, compiled
//! only for `testkit` builds. The two `aether-dispatch-core` predicates the suite
//! reaches through `super::` are re-exported here for the same reason.

pub(crate) use aether_dispatch_core::pure::local_candidate_failure_should_apply_key_effects;

pub(crate) use aether_gateway_orchestration::effects::{
    apply_local_execution_effect, apply_local_stream_failure_effects,
    apply_local_stream_success_effects, LocalAdaptiveRateLimitEffect, LocalAdaptiveSuccessEffect,
    LocalAttemptFailureEffect, LocalExecutionEffect, LocalExecutionEffectContext,
    LocalHealthFailureEffect, LocalHealthSuccessEffect, LocalOAuthInvalidationEffect,
    LocalOAuthSuccessEffect, LocalStreamFailureEffect,
};

pub(crate) use aether_gateway_orchestration::test_support::{
    execution_plan_bearer_matches_transport, ProviderKeyEffectLockPool,
};

#[path = "effects/tests.rs"]
mod tests;
