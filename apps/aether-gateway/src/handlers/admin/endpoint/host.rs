//! `impl EndpointHost for AppState`: the one place that says this process is the
//! endpoint host.
//!
//! The fully-qualified `AppState::x(self, …)` form is deliberate: `AppState` also
//! implements the scheduler's `SchedulerRuntimeState`, which carries
//! `provider_key_rpm_reset_at` with the same signature.
//!
//! The four health-monitor methods take two option structs and the `?dimension=` enum.
//! They live in `aether_gateway_data::health_options`, because the two readers are the
//! public catalogue in this binary and the admin family in `aether-domain-endpoint`, and
//! neither can name the other's types. Only `update_provider_catalog_key_health_state`
//! needs a `map_err`; `into_contract_error` keeps a `Client { status }` a client error.

use std::future::Future;

use aether_domain_endpoint::{
    ApiFormatHealthMonitorOptions, EndpointHost, HealthMonitorRelationDimension,
    ModelHealthMonitorOptions,
};
use aether_contracts::ContractError;
use serde_json::Value;

use crate::{AppState, GatewayError};

impl EndpointHost for AppState {
    // --- the four public health-monitor views ---------------------------------
    //
    // The two option structs exist because the public catalogue renders the same
    // payloads with different columns.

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
                options,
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
                options,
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
                dimension,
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
