//! Public test-only builders for integration tests.
//!
//! These deliberately avoid the app's `#[cfg(test)]` modules so a separate
//! integration crate can assemble the real gateway state with the `testkit`
//! feature.

use std::sync::Arc;

use aether_contracts::{ExecutionPlan, ExecutionResult};
use aether_gateway_data::GatewayDataState;

use crate::AppState;

impl AppState {
    /// Install a fully-built data state. Callers are responsible for providing
    /// the repositories that the scenario needs.
    pub fn with_data_state_for_testkit(mut self, data: GatewayDataState) -> Self {
        // Request-execution fixtures provide candidate and provider data but
        // bypass the production bootstrap that creates the system-default
        // routing group. Keep that contract for integration fixtures too.
        let data = if data.has_minimal_candidate_selection_reader()
            && data.has_provider_catalog_reader()
            && !data.has_routing_group_reader()
            && !data.has_routing_group_writer()
        {
            data.with_system_default_routing_group_for_tests()
        } else {
            data
        };
        self.data = Arc::new(data);
        self.request_candidate_queue = None;
        self
    }

    /// Script a fixed sync execution result for integration tests.
    pub fn with_sync_execution_result_for_testkit(
        self,
        result: serde_json::Value,
    ) -> Self {
        self.with_execution_runtime_sync_override_for_testkit(move |_| {
            serde_json::from_value(result.clone()).map_err(|error| {
                format!("test execution result should deserialize: {error}")
            })
        })
    }

    /// Script a sync execution result from the incoming plan.
    pub fn with_execution_runtime_sync_override_for_testkit<F>(mut self, override_fn: F) -> Self
    where
        F: Fn(&ExecutionPlan) -> Result<ExecutionResult, String> + Send + Sync + 'static,
    {
        self.sync_execution_runtime = Arc::new(crate::execution_runtime::sync::ClosureSyncExecutionRuntime(
            Arc::new(move |plan: &ExecutionPlan| {
                override_fn(plan).map_err(crate::GatewayError::Internal)
            }),
        ));
        self.execution_runtime_override_base_url =
            Some("testkit-execution-runtime".to_string());
        self
    }

    /// Script a stream response from the incoming plan. Returning `None` lets
    /// the normal in-process path run; `Some(Err(_))` is a transport failure.
    pub fn with_execution_runtime_stream_override_for_testkit<F>(mut self, override_fn: F) -> Self
    where
        F: for<'a> Fn(
                &'a ExecutionPlan,
            ) -> Option<
                Result<Option<axum::http::Response<axum::body::Body>>, String>,
            > + Send
            + Sync
            + 'static,
    {
        self.stream_remote_runtime = Arc::new(
            crate::execution_runtime::stream::ClosureStreamExecutionRuntime::new(
                move |request| {
                    override_fn(request.plan).map(|result| {
                        result.map_err(crate::GatewayError::Internal)
                    })
                },
            ),
        );
        self.execution_runtime_override_base_url =
            Some("testkit-execution-runtime".to_string());
        self
    }
}
