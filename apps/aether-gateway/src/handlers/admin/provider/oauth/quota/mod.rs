//! The per-provider quota probes: shims over `aether_admin_provider::oauth_quota`.
//!
//! Wave 4c moved the whole directory into the crate — the five family modules,
//! the dispatch table, the execution-plan builder and the quota-refresh
//! persistence layer. What is left here is the three module paths the rest of the
//! app still spells:
//!
//! * `oauth::quota::dispatch::refresh_provider_pool_quota_locally` — the quota
//!   routes, the maintenance pool-quota probe and the account self-check;
//! * `oauth::quota::shared::{provider_type_supports_quota_refresh,
//!   provider_quota_refresh_endpoint_for_provider,
//!   provider_quota_refresh_missing_endpoint_message,
//!   unsupported_provider_quota_refresh_message, normalize_string_id_list}` — the
//!   same callers;
//! * `oauth::quota::codex::consume_codex_reset_credit_locally` — the Codex reset
//!   credit route in `provider/endpoint_keys/mutations/`.
//!
//! The shims are glob re-exports so a later cleanup can delete them and let each
//! call site name the crate, exactly as waves 1–4a left `shared/`, `crud/` and
//! the rest.
//!
//! # What stayed
//!
//! `shared_tests` — 19 state-machine tests over a real `AppState::new()` and
//! the testkit's in-memory provider-catalog repository: they seal credentials
//! with the development key ring and then drive `reserve_codex_account_reset` /
//! `complete_codex_account_reset` / `persist_*_quota_refresh_state` through the
//! process's own data layer, which is the only thing that can prove the CAS
//! orderings hold end to end. The crate's copies of the three *pure* tests
//! (redirect-header forcing and the two origin-policy cases) moved with the code.
//!
//! The tests import from `aether_admin_provider::oauth_quota` directly rather
//! than through these shims: they need the crate's `pub` reset-state types and
//! the `AdminAppState` alias, neither of which belongs in a re-export list whose
//! only job is to keep three call sites compiling.

pub(crate) mod codex {}

pub(crate) mod dispatch {
    pub(crate) use aether_admin_provider::oauth_quota::dispatch::*;
}

pub(crate) mod shared {
    pub(crate) use aether_admin_provider::oauth_quota::shared::*;
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod shared_tests;
