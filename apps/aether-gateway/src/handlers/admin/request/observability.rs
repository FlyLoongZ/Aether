use crate::AppState;
use crate::GatewayError;

/// Admin-handler methods `Deref` puts within reach of `AdminAppState<'_>`.
///
/// `find_request_usage_by_id` and `find_request_usage_body_by_id` used to live
/// here; they were one-line forwards to `self.data`, their only caller was
/// `handlers/admin/observability`, and that family now calls the named
/// `AdminHostCore` forwards from `aether-admin-observability`.
impl AppState {
    pub(crate) async fn build_api_format_health_monitor_payload(
        &self,
        lookback_hours: u64,
        per_format_limit: usize,
        options: crate::handlers::public::ApiFormatHealthMonitorOptions,
    ) -> Option<serde_json::Value> {
        crate::handlers::public::build_api_format_health_monitor_payload(
            self,
            lookback_hours,
            per_format_limit,
            options,
        )
        .await
    }

    pub(crate) async fn build_model_health_monitor_payload(
        &self,
        lookback_hours: u64,
        model_limit: usize,
        per_model_limit: usize,
        options: crate::handlers::public::ModelHealthMonitorOptions,
    ) -> Option<serde_json::Value> {
        crate::handlers::public::build_model_health_monitor_payload(
            self,
            lookback_hours,
            model_limit,
            per_model_limit,
            options,
        )
        .await
    }

    pub(crate) async fn build_provider_health_monitor_payload(
        &self,
        lookback_hours: u64,
        provider_limit: usize,
        per_provider_model_limit: usize,
        per_model_event_limit: usize,
    ) -> Option<serde_json::Value> {
        crate::handlers::public::build_provider_health_monitor_payload(
            self,
            lookback_hours,
            provider_limit,
            per_provider_model_limit,
            per_model_event_limit,
        )
        .await
    }

    pub(crate) async fn build_related_health_monitor_payload(
        &self,
        lookback_hours: u64,
        dimension: crate::handlers::public::HealthMonitorRelationDimension,
        value: &str,
        related_limit: usize,
        per_item_limit: usize,
    ) -> Option<serde_json::Value> {
        crate::handlers::public::build_related_health_monitor_payload(
            self,
            lookback_hours,
            dimension,
            value,
            related_limit,
            per_item_limit,
            true,
        )
        .await
    }

    pub(crate) async fn execute_execution_runtime_sync_plan(
        &self,
        trace_id: Option<&str>,
        plan: &aether_contracts::ExecutionPlan,
    ) -> Result<aether_contracts::ExecutionResult, GatewayError> {
        crate::execution_runtime::execute_execution_runtime_sync_plan(self, trace_id, plan).await
    }
}
