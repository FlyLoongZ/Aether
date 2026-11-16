//! `impl EndpointHost for AppState` — the one place that says "this process is
//! the endpoint host".
//!
//! Seven methods, in the three groups the crate's `host` module documents:
//!
//! | group | methods | app body |
//! | --- | --- | --- |
//! | the four public health-monitor views | `build_{api_format,model,provider,related}_health_monitor_payload` | one-line forwards to `AppState::build_*` (`handlers/admin/request/observability.rs`), which are one-line forwards to `handlers::public::catalog_helpers` |
//! | the recovery write | `update_provider_catalog_key_health_state` | `AppState`'s inherent method: the data write plus `invalidate_provider_routing_caches()` |
//! | the RPM watermark | `mark_provider_key_rpm_reset`, `provider_key_rpm_reset_at` | `AppState`'s inherent methods over `provider_key_rpm_resets` |
//!
//! The fully-qualified `AppState::x(self, …)` form is deliberate: `AppState` also
//! implements the scheduler's `SchedulerRuntimeState`, which carries
//! `provider_key_rpm_reset_at` with the same signature, and the fully-qualified
//! inherent form cannot be mistaken for the trait's. They agree today (the trait
//! impl delegates here); spelling it this way keeps them from having to.
//!
//! # The three mirrors
//!
//! The four health-monitor methods take three values the app's
//! `catalog_helpers.rs` owns: two option structs and the `?dimension=` enum. The
//! crate carries mirrors (`aether_admin_endpoint::options`) because that module is
//! `pub(crate)` in this binary, and this file is the only place the two spellings
//! meet. All three convert field-for-field; nothing is re-derived.
//!
//! # `map_err`
//!
//! One. `update_provider_catalog_key_health_state` answers
//! [`GatewayError`](crate::GatewayError), and `GatewayError::into_contract_error`
//! is what keeps a `Client { status }` a client error across the boundary. The
//! other six answer `Option` or a bare `u64` and need no conversion — which is
//! also why the crate has no `DataLayerError → ContractError` site at all: the
//! family flattens every data-layer read to `Option` before it ever reaches here.

use std::future::Future;

use aether_admin_endpoint::options::{
    ApiFormatHealthMonitorOptions, HealthMonitorRelationDimension, ModelHealthMonitorOptions,
};
use aether_admin_endpoint::EndpointHost;
use aether_contracts::ContractError;
use serde_json::Value;

use crate::handlers::public::{
    ApiFormatHealthMonitorOptions as AppApiFormatHealthMonitorOptions,
    HealthMonitorRelationDimension as AppHealthMonitorRelationDimension,
    ModelHealthMonitorOptions as AppModelHealthMonitorOptions,
};
use crate::{AppState, GatewayError};

impl EndpointHost for AppState {
    // ---------------------------------------------------------------------
    // 1. The four public health-monitor views
    //
    // One-line forwards. The two option structs exist because the public
    // catalogue renders the same payloads with different columns; the admin view
    // asks for provider and key counts and never for the local api path.
    // ---------------------------------------------------------------------

    fn build_api_format_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        per_format_limit: usize,
        options: ApiFormatHealthMonitorOptions,
    ) -> impl Future<Output = Option<Value>> + Send + 'a {
        async move {
            AppState::build_api_format_health_monitor_payload(
                self,
                lookback_hours,
                per_format_limit,
                AppApiFormatHealthMonitorOptions {
                    include_api_path: options.include_api_path,
                    include_provider_count: options.include_provider_count,
                    include_key_count: options.include_key_count,
                },
            )
            .await
        }
    }

    fn build_model_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        model_limit: usize,
        per_model_limit: usize,
        options: ModelHealthMonitorOptions,
    ) -> impl Future<Output = Option<Value>> + Send + 'a {
        async move {
            AppState::build_model_health_monitor_payload(
                self,
                lookback_hours,
                model_limit,
                per_model_limit,
                AppModelHealthMonitorOptions {
                    include_provider_count: options.include_provider_count,
                },
            )
            .await
        }
    }

    fn build_provider_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        provider_limit: usize,
        per_provider_model_limit: usize,
        per_model_event_limit: usize,
    ) -> impl Future<Output = Option<Value>> + Send + 'a {
        async move {
            AppState::build_provider_health_monitor_payload(
                self,
                lookback_hours,
                provider_limit,
                per_provider_model_limit,
                per_model_event_limit,
            )
            .await
        }
    }

    fn build_related_health_monitor_payload<'a>(
        &'a self,
        lookback_hours: u64,
        dimension: HealthMonitorRelationDimension,
        value: &'a str,
        related_limit: usize,
        per_item_limit: usize,
    ) -> impl Future<Output = Option<Value>> + Send + 'a {
        async move {
            // `AppState`'s wrapper pins `include_provider_info: true`, which is
            // what the console wants and what the crate's trait assumes.
            AppState::build_related_health_monitor_payload(
                self,
                lookback_hours,
                dimension.into(),
                value,
                related_limit,
                per_item_limit,
            )
            .await
        }
    }

    // ---------------------------------------------------------------------
    // 2. The one catalogue write that also drops the routing caches
    // ---------------------------------------------------------------------

    fn update_provider_catalog_key_health_state<'a>(
        &'a self,
        key_id: &'a str,
        is_active: bool,
        health_by_format: Option<&'a Value>,
        circuit_breaker_by_format: Option<&'a Value>,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::update_provider_catalog_key_health_state(
                self,
                key_id,
                is_active,
                health_by_format,
                circuit_breaker_by_format,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    // ---------------------------------------------------------------------
    // 3. The RPM reset watermark
    // ---------------------------------------------------------------------

    fn mark_provider_key_rpm_reset(&self, key_id: &str, now_unix_secs: u64) {
        AppState::mark_provider_key_rpm_reset(self, key_id, now_unix_secs)
    }

    fn provider_key_rpm_reset_at(&self, key_id: &str, now_unix_secs: u64) -> Option<u64> {
        AppState::provider_key_rpm_reset_at(self, key_id, now_unix_secs)
    }
}

/// The crate's `?dimension=` mirror → this binary's.
///
/// Legal here and not in the crate: the target type is local to this crate, so
/// the orphan rule allows the `From`. It is the same three variants, and the
/// crate's `parse` is the one that decided which variant this is — re-parsing the
/// query string here would be a second answer to what the `400` says.
impl From<HealthMonitorRelationDimension> for AppHealthMonitorRelationDimension {
    fn from(dimension: HealthMonitorRelationDimension) -> Self {
        match dimension {
            HealthMonitorRelationDimension::Endpoint => Self::Endpoint,
            HealthMonitorRelationDimension::Model => Self::Model,
            HealthMonitorRelationDimension::Provider => Self::Provider,
        }
    }
}
