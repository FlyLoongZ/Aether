//! The capabilities this family needs from the process it runs in.
//!
//! The only implementor is the gateway's `AppState`, inside the binary. The rule:
//! anything reachable through `AdminHostCore::data()` or `runtime()` does not go
//! here, so the `has_*` readers and the plain forwards become `state.data()`. The
//! RPM reset watermark is a `Mutex<HashMap<..>>` on `AppState`, not a runtime lane.
//!
//! [`ProviderHost`] is a supertrait because the dispatcher hands two of its four
//! prefixes to the provider family, which already owns them. What remains: the
//! four health-monitor views, whose payload builders are shared with the public
//! catalogue, and the one catalogue write that also drops the routing caches.

use std::future::Future;

use aether_admin_provider::ProviderHost;
use aether_contracts::ContractError;
use aether_gateway_data::health_options::{
    ApiFormatHealthMonitorOptions, HealthMonitorRelationDimension, ModelHealthMonitorOptions,
};
use serde_json::Value;

/// What `endpoint` cannot get from `AdminHostCore::data()` or `runtime()`, on top
/// of everything [`ProviderHost`] already answers through this family's dispatcher.
pub trait EndpointHost: ProviderHost {
    // ---------------------------------------------------------------------
    // 1. The four admin health-monitor views: `None` means the data layer this view
    // needs is not configured, which every caller renders as the route's `503`.
    // ---------------------------------------------------------------------

    /// The api-format health monitor: per format, a 60-segment timeline plus the provider and
    /// key counts the console renders beside it, built by
    /// `handlers::public::build_api_format_health_monitor_payload`, which the public catalogue
    /// also renders.
    fn build_api_format_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        per_format_limit: usize,
        options: ApiFormatHealthMonitorOptions,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    /// The model health monitor: per model, the timeline, the latency/TPS readings and the
    /// recent events, built by `handlers::public::build_model_health_monitor_payload`, which
    /// the public catalogue also renders.
    fn build_model_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        model_limit: usize,
        per_model_limit: usize,
        options: ModelHealthMonitorOptions,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    /// The provider health monitor: per provider, its models, their timelines and the recent
    /// events per model. Built by `handlers::public::build_provider_health_monitor_payload`,
    /// which takes no option struct because every caller renders the same four counters.
    fn build_provider_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        provider_limit: usize,
        per_provider_model_limit: usize,
        per_model_event_limit: usize,
    ) -> impl Future<Output = Option<Value>> + Send + 'a;

    /// The related-rows view: given one api format, model or provider, what is around
    /// it. `dimension` is [`HealthMonitorRelationDimension`], the type the app parses
    /// the query parameter into, so nothing converts; `include_provider_info` is fixed
    /// `true` by the admin caller and so is not a parameter.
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

    /// Overwrite one key's health/circuit snapshot and reactivate it, then drop the routing
    /// caches if the write landed. `is_active` is part of the write because this route also
    /// re-enables the key, and the transport snapshot reads it.
    fn update_provider_catalog_key_health_state<'a>(
        &'a self,
        key_id: &'a str,
        is_active: bool,
        health_by_format: Option<&'a Value>,
        circuit_breaker_by_format: Option<&'a Value>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // 3. The RPM reset watermark: one `Mutex<HashMap<key_id, reset_at>>`, pruned to
    // the RPM window on every access, shared with the request path's own accounting.
    // ---------------------------------------------------------------------

    /// Record that one key's RPM counter was reset at `now_unix_secs`.
    ///
    /// Prunes every watermark older than the RPM window first, which is what keeps
    /// the map bounded without a sweeper.
    fn mark_provider_key_rpm_reset(&self, key_id: &str, now_unix_secs: u64);

    /// The instant one key's RPM counter was last reset, if it is still inside the
    /// window; `None` means "no reset in the window", which
    /// `count_recent_rpm_requests_for_provider_key_since` reads as "count the whole
    /// window". Prunes like the write does.
    fn provider_key_rpm_reset_at(&self, key_id: &str, now_unix_secs: u64) -> Option<u64>;
}
