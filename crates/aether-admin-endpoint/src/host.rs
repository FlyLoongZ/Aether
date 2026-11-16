//! The capabilities this family needs from the process it runs in.
//!
//! `H` is deliberately a generic: the only implementor is the gateway's
//! `AppState`, and that impl lives in
//! `apps/aether-gateway/src/handlers/admin/endpoint/host.rs` because only the
//! binary knows what a process is.
//!
//! # The rule, applied
//!
//! "Anything a handler can reach through `AdminHostCore::data()` or
//! `AdminHostCore::runtime()` does not go on this trait." The nine files this
//! crate was cut from spell 24 distinct `state.*` methods in 52 calls, and 17 of
//! the 24 never reach this trait:
//!
//! | went where | methods | app body that stopped being a method |
//! | --- | --- | --- |
//! | `state.data()` | `has_provider_catalog_data_reader` (12), `has_usage_data_reader` (3), `has_request_candidate_data_reader` (3), `has_provider_catalog_data_writer` (2) | one `self.data.has_*` line each |
//! | `state.data()` | `list_provider_catalog_key_summaries_by_provider_ids` (3) | one-line forward |
//! | `state.data()` | `read_recent_request_candidates` (1) | one-line forward |
//! | `state.data()` | `aggregate_finalized_request_candidate_timeline_by_endpoint_ids_since` (1) | one-line forward |
//! | already on `ProviderHost` | `read_provider_catalog_keys_by_ids` (4), `list_provider_catalog_endpoints_by_provider_ids` (4), `list_provider_catalog_providers` (3), `read_provider_catalog_providers_by_ids` (2) | the envelope-opening reads wave 5 added |
//! | this crate | `build_admin_{health_summary,key_health,key_rpm,endpoint_health_status}_payload`, `recover_{admin,all_admin}_key_health` (6) | the bodies are this crate's `health_builders` now |
//!
//! Note that the four `has_*` readers are *not* the `cfg(test)`-short-circuiting
//! kind `aether-admin-observability` had to keep on its trait: all four are a
//! bare `self.data.has_*()`, so `data()` answers them identically in every build.
//!
//! `runtime()` is not touched at all. Nothing in this family reads the cache /
//! queue / epoch handles; the one piece of process memory it does touch (the RPM
//! reset watermark) is a `Mutex<HashMap<..>>` on `AppState`, not a runtime lane.
//!
//! # Why `EndpointHost: ProviderHost`
//!
//! [`crate::maybe_build_local_admin_endpoints_response`] is the family's
//! dispatcher and it ends by handing two prefixes to the provider family:
//! `/api/admin/endpoints/keys/**` to
//! [`aether_admin_provider::endpoint_keys`] and `/api/admin/endpoints/**` to
//! [`aether_admin_provider::endpoints_admin`]. Both entry points are generic over
//! `H: ProviderHost + ?Sized`, and both are *the same* family the provider crate
//! already owns — re-deriving them here would be a second answer to "which keys
//! exist", so the bound is inherited instead. In practice this costs nothing: the
//! only host is `AppState`, which implements `ProviderHost` in
//! `handlers/admin/provider/mod.rs`.
//!
//! # What remains, and why `data()` cannot express it
//!
//! Seven methods in three groups.
//!
//! 1. **The four admin health-monitor views** (group 1 below). Their bodies are
//!    `apps/aether-gateway/src/handlers/public/catalog_helpers.rs` — the *public*
//!    catalogue's four payload builders (~1,100 lines that read usage breakdowns,
//!    request candidates, usage audits and the provider catalogue and fold them
//!    into four different shapes). They are shared with the public catalogue: two
//!    copies would let the console and the public site disagree about the same
//!    window, which is the one failure these views exist to make impossible. The
//!    two option structs they take are mirrored in [`crate::options`].
//! 2. **[`update_provider_catalog_key_health_state`](EndpointHost::update_provider_catalog_key_health_state)**
//!    (group 2). A data write that also calls `invalidate_provider_routing_caches()`
//!    — nine caches, and only when the write landed. The recovery routes are the
//!    caller, and a caller that skipped the invalidation would leave a key the
//!    console just marked healthy routing as unhealthy until some unrelated write
//!    dropped the caches. Same argument as every other "write + cache drop" in
//!    `ProviderHost`; it is *not* there because the provider family never needed
//!    the non-CAS form (it uses `compare_and_update_provider_catalog_key_health_state`).
//! 3. **The RPM reset watermark** (group 3). `AppState::provider_key_rpm_resets` is
//!    a `Mutex<HashMap<String, u64>>` pruned to `PROVIDER_KEY_RPM_WINDOW_SECS` on
//!    every access, shared with the request path's own RPM accounting. It is not a
//!    repository and not a runtime lane, so there is nothing to reach it through.

use std::future::Future;

use aether_admin_provider::ProviderHost;
use aether_contracts::ContractError;
use serde_json::Value;

use crate::options::{
    ApiFormatHealthMonitorOptions, HealthMonitorRelationDimension, ModelHealthMonitorOptions,
};

/// What `endpoint` cannot get from `AdminHostCore::data()` or
/// `AdminHostCore::runtime()` — on top of everything [`ProviderHost`] already
/// answers, which this family inherits because its dispatcher delegates two of
/// its four prefixes to that family.
pub trait EndpointHost: ProviderHost {
    // ---------------------------------------------------------------------
    // 1. The four admin health-monitor views
    //
    // `None` from any of them means "the data layer this view needs is not
    // configured"; every caller renders that as the route's `503`
    // (`Admin endpoint health data unavailable`). The builders are already
    // total over their inputs, so the crate does not re-derive the conditions.
    // ---------------------------------------------------------------------

    /// The api-format health monitor: per format, a 60-segment timeline plus the
    /// provider and key counts the console renders beside it.
    ///
    /// The body is `handlers::public::build_api_format_health_monitor_payload`,
    /// which the public catalogue also renders. `options` says which columns this
    /// caller wants; the console asks for provider and key counts and *not* the
    /// api path, which is why the options cross at all.
    fn build_api_format_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        per_format_limit: usize,
        options: ApiFormatHealthMonitorOptions,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    /// The model health monitor: per model, the timeline, the latency/TPS
    /// readings and the recent events.
    ///
    /// The body is `handlers::public::build_model_health_monitor_payload`, which
    /// the public catalogue also renders.
    fn build_model_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        model_limit: usize,
        per_model_limit: usize,
        options: ModelHealthMonitorOptions,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    /// The provider health monitor: per provider, its models, their timelines and
    /// the recent events per model.
    ///
    /// The body is `handlers::public::build_provider_health_monitor_payload`. It
    /// takes no option struct — every caller renders the same four counters.
    fn build_provider_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        provider_limit: usize,
        per_provider_model_limit: usize,
        per_model_event_limit: usize,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    /// The related-rows view: given one api format, model or provider, what is
    /// around it.
    ///
    /// The body is `handlers::public::build_related_health_monitor_payload`. The
    /// dimension is the crate's [`HealthMonitorRelationDimension`]; the app
    /// converts it to its own copy of the same three variants. `include_provider_info`
    /// is fixed `true` by the admin caller, which is why it is not a parameter
    /// here — the public catalogue is the one that varies it.
    fn build_related_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        dimension: HealthMonitorRelationDimension,
        value: &'a str,
        related_limit: usize,
        per_item_limit: usize,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 2. The one catalogue write that also drops the routing caches
    // ---------------------------------------------------------------------

    /// Overwrite one key's health/circuit snapshot and reactivate it, then drop
    /// the routing caches if the write landed.
    ///
    /// Two callers, both key recovery: the per-format form (which writes the
    /// default payload under one format) and the recover-all form (which writes
    /// `{}` — "every format back to healthy"). `is_active` is part of the write
    /// because this admin API also re-enables the key, and `is_active` is read by
    /// the transport snapshot, which is why the cache drop is not optional.
    fn update_provider_catalog_key_health_state<'a>(
        &'a self,
        key_id: &'a str,
        is_active: bool,
        health_by_format: Option<&'a Value>,
        circuit_breaker_by_format: Option<&'a Value>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. The RPM reset watermark
    //
    // Process memory: one `Mutex<HashMap<key_id, reset_at>>`, pruned to the RPM
    // window on every access, written by `DELETE /api/admin/endpoints/rpm/key/{id}`
    // and read by both the RPM view and the request path's own RPM accounting.
    // ---------------------------------------------------------------------

    /// Record that one key's RPM counter was reset at `now_unix_secs`.
    ///
    /// Prunes every watermark older than the RPM window first, which is what keeps
    /// the map bounded without a sweeper.
    fn mark_provider_key_rpm_reset(&self, key_id: &str, now_unix_secs: u64);

    /// The instant one key's RPM counter was last reset, if it is still inside
    /// the window.
    ///
    /// `None` means "no reset in the window", which
    /// `count_recent_rpm_requests_for_provider_key_since` reads as "count the
    /// whole window". Prunes like the write does.
    fn provider_key_rpm_reset_at(&self, key_id: &str, now_unix_secs: u64) -> Option<u64>;
}
