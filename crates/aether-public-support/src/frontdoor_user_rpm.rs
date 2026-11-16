//! The process's front-door user-RPM limiter, as the rate-limit-status view reads it.
//!
//! `apps/aether-gateway/src/rate_limit.rs` owns the instance, held as
//! `Arc<FrontdoorUserRpmLimiter>` on `AppState` and cloned per request. Neither
//! `data()` nor the runtime-state lane can answer for it: the bucket arithmetic, the
//! counter key format (`rpm:user:{id}:{bucket}` and its two siblings), the cached
//! system default and the in-process fallback map are the limiter's own memory. Those
//! keys are why this is a handle: a second copy of the key format would drift
//! silently and report `0` of `N` used forever.
//!
//! `async_trait` rather than RPITIT because the handle is a trait object, which the
//! three async capabilities need.

use aether_contracts::ContractError;
use async_trait::async_trait;

/// What `/api/monitoring/rate-limit-status` asks of the process's limiter.
/// Obtained from
/// [`SupportHost::frontdoor_user_rpm`](crate::SupportHost::frontdoor_user_rpm); the two
/// async methods take no `state` argument because the handle already carries it.
#[async_trait]
pub trait FrontdoorUserRpmStatus: Send + Sync {
    /// One bucket's width in seconds — the `window` the payload renders.
    fn bucket_seconds(&self) -> u64;

    /// The bucket `now_ts` falls into.
    fn current_bucket(&self, now_ts: u64) -> u64;

    /// Seconds until the current bucket ends, at least one.
    fn retry_after(&self, now_ts: u64) -> u64;

    /// The counter key the front door consumes for one user in `bucket`.
    fn user_scope_key(&self, user_id: &str, bucket: u64) -> String;

    /// The counter key the front door consumes for one API key in `bucket`.
    fn key_scope_key(&self, api_key_id: &str, bucket: u64) -> String;

    /// The counter key a standalone key's own quota uses in `bucket`.
    fn standalone_scope_key(&self, api_key_id: &str, bucket: u64) -> String;

    /// The system-wide default RPM, through the limiter's read-through cache.
    ///
    /// `Err` is the runtime/config read that filled the cache; the handler logs
    /// it and renders `0`, exactly as it did before the move.
    async fn current_system_default_limit(&self) -> Result<u32, ContractError>;

    /// One counter's value: shared runtime state first, in-process fallback second.
    /// `Err` only when the runtime state failed *and* `allow_local_fallback` is off;
    /// the handler logs it and renders `0`.
    async fn get_scope_count(&self, scope_key: &str, bucket: u64) -> Result<u32, ContractError>;
}
