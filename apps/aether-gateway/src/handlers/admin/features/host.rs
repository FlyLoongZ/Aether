//! `impl FeaturesHost for AppState`: the single place that says this process is
//! the features host. The crate returns [`ContractError`]; the app returns its own
//! `GatewayError`.
//!
//! [`GatewayError::into_contract_error`] is the only conversion that preserves
//! `Client { status }`, so each delegation narrows the error there and nowhere
//! else. They spell `AppState::x(self, …)` rather than `self.x(…)` on purpose:
//! `AppState` implements three host traits that each carry
//! `read_provider_transport_snapshot`, `resolve_transport_proxy_snapshot` and
//! `execute_execution_runtime_sync_plan`, so a bare `self.x(..)` would resolve to
//! the trait's method. `submit_provider_delete_task` is the only method that
//! constructs a handle, for `crate::task_runtime::submit_provider_delete_task`.

use std::future::Future;

use aether_admin_features::FeaturesHost;
use aether_contracts::{ContractError, ExecutionPlan, ExecutionResult, ProxySnapshot};
use aether_provider_transport::GatewayProviderTransportSnapshot;

use crate::admin_api::AdminAppState;
use crate::{AppState, GatewayError};

impl FeaturesHost for AppState {
    fn read_provider_transport_snapshot<'a>(
        &'a self,
        provider_id: &'a str,
        endpoint_id: &'a str,
        key_id: &'a str,
    ) -> impl Future<Output = Result<Option<GatewayProviderTransportSnapshot>, ContractError>> + Send + 'a
    {
        async move {
            AppState::read_provider_transport_snapshot(self, provider_id, endpoint_id, key_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn resolve_transport_proxy_snapshot<'a>(
        &'a self,
        transport: &'a GatewayProviderTransportSnapshot,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a {
        // No `map_err`: the app's resolver already collapsed "no proxy" and
        // "proxy node unavailable" into `None`/an unavailable snapshot, and both
        // are rendered into the execution plan.
        async move { AppState::resolve_transport_proxy_snapshot(self, transport).await }
    }

    fn execute_execution_runtime_sync_plan<'a>(
        &'a self,
        trace_id: Option<&'a str>,
        plan: &'a ExecutionPlan,
    ) -> impl Future<Output = Result<ExecutionResult, ContractError>> + Send + 'a {
        async move {
            AppState::execute_execution_runtime_sync_plan(self, trace_id, plan)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn submit_provider_delete_task<'a>(
        &'a self,
        provider_id: &'a str,
        created_by: Option<&'a str>,
    ) -> impl Future<Output = Result<Option<String>, ContractError>> + Send + 'a {
        async move {
            crate::task_runtime::submit_provider_delete_task(
                &AdminAppState::new(self),
                provider_id,
                created_by,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }
}
