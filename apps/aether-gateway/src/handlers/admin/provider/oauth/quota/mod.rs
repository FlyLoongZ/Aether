//! The per-provider quota probes: the app-side residue of the family.
//!
//! The directory lives in `aether_domain_provider::oauth_quota`; app-side callers name the
//! crate directly.
//!
//! `shared_tests` are the state-machine tests over a real `AppState::new()` and the
//! testkit's in-memory provider-catalog repository. They seal credentials with the
//! development key ring, then drive `reserve_codex_account_reset`,
//! `complete_codex_account_reset` and `persist_*_quota_refresh_state` through the
//! process's own data layer, which is the only thing that can prove the CAS orderings
//! hold end to end. They import from `aether_domain_provider::oauth_quota` directly: they
//! need the crate's `pub` reset-state types and the `AdminAppState` alias.

#[cfg(test)]
#[path = "shared_tests.rs"]
mod shared_tests;
