//! `impl FeaturesHost for AppState`: the single place that says "this process is
//! the features host".
//!
//! # Why every async method's body is one delegation and one `map_err`
//!
//! The crate returns [`ContractError`]; the app returns its own `GatewayError`.
//! [`GatewayError::into_contract_error`] is the only conversion that preserves
//! `Client { status }`, so each delegation narrows the error there and nowhere
//! else. Reach for `AppState::x(self, …)` rather than `self.x(…)` on purpose: the
//! fully-qualified form keeps each delegation one readable line and pins the
//! *inherent* method — `AppState` now implements three host traits that each
//! carry a `read_provider_transport_snapshot` / `resolve_transport_proxy_snapshot`
//! / `execute_execution_runtime_sync_plan`, and a bare `self.x(..)` would be the
//! trait's again.
//!
//! # The four delegations and the one body
//!
//! Four of the five methods forward to an `AppState` method that already existed:
//! the cached transport snapshot, the proxy resolver, the execution-runtime call
//! and the delete-task submitter. `attach_admin_audit_response` forwards to
//! `handlers::shared`, which is the app's audit subsystem rather than an
//! `AppState` method.
//!
//! `submit_provider_delete_task` is the only one that has to *construct* a
//! handle: `crate::task_runtime::submit_provider_delete_task` takes an
//! `AdminAppState<'_>`, so the body wraps `self` in one. That is the whole
//! reason the handle type is not needed anywhere else in this file.

use std::future::Future;

use aether_admin_features::FeaturesHost;
use aether_contracts::{ContractError, ExecutionPlan, ExecutionResult, ProxySnapshot};
use aether_provider_transport::GatewayProviderTransportSnapshot;
use axum::body::Body;
use axum::response::Response;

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

    fn attach_admin_audit_response(
        &self,
        response: Response<Body>,
        event_name: &'static str,
        action: &'static str,
        target_type: &'static str,
        target_id: &str,
    ) -> Response<Body> {
        crate::handlers::shared::attach_admin_audit_response(
            response,
            event_name,
            action,
            target_type,
            target_id,
        )
    }
}
