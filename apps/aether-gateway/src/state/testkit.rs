//! Public test-only builders for integration tests.
//!
//! These deliberately avoid the app's `#[cfg(test)]` modules so a separate
//! integration crate can assemble the real gateway state with the `testkit`
//! feature.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use aether_contracts::{ExecutionPlan, ExecutionResult};
use aether_gateway_data::GatewayDataState;

use crate::AppState;

impl AppState {
    /// Borrow the data state installed on this app state.
    ///
    /// Integration scenarios need the same `GatewayDataState` handle the app's
    /// own `cfg(test)` scenarios reach through the private `data` field, e.g.
    /// to update the default routing group before the router is built.
    pub fn data_state_for_testkit(&self) -> Arc<GatewayDataState> {
        Arc::clone(&self.data)
    }

    /// Seed a provider-delete task so admin status/audit endpoints can be
    /// exercised without racing a real background deletion.
    pub fn put_provider_delete_task_for_testkit(
        &self,
        task: aether_task_runtime::ProviderDeleteTaskState,
    ) {
        self.provider_delete_tasks
            .lock()
            .expect("provider delete tasks cache should lock")
            .insert(task.task_id.clone(), task);
    }

    pub async fn read_provider_transport_snapshot_for_testkit(
        &self,
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
    ) -> Result<
        Option<aether_provider_transport::GatewayProviderTransportSnapshot>,
        String,
    > {
        self.read_provider_transport_snapshot(provider_id, endpoint_id, key_id)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn force_local_oauth_refresh_entry_for_testkit(
        &self,
        transport: &aether_provider_transport::GatewayProviderTransportSnapshot,
    ) -> Result<Option<aether_provider_transport::CachedOAuthEntry>, String> {
        self.force_local_oauth_refresh_entry(transport)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn resolve_local_oauth_request_auth_for_testkit(
        &self,
        transport: &aether_provider_transport::GatewayProviderTransportSnapshot,
    ) -> Result<Option<aether_provider_transport::LocalResolvedOAuthRequestAuth>, String> {
        self.resolve_local_oauth_request_auth(transport)
            .await
            .map_err(|error| error.to_string())
    }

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
        // The admin audit sink is process-global and configured by the app's
        // own state constructors. A testkit-built state does not go through
        // them, so mirror that wiring here when the fixture installs a writer;
        // states without one leave any already-installed writer untouched so
        // concurrently running scenarios cannot clear each other's sink.
        if let Some(writer) = data.audit_log_writer() {
            crate::audit::configure_global_audit_writer(Some(writer));
        }
        self.data = Arc::new(data);
        self.request_candidate_queue = None;
        self
    }

    /// Script a fixed sync execution result for integration tests.
    pub fn with_sync_execution_result_for_testkit(self, result: serde_json::Value) -> Self {
        self.with_execution_runtime_sync_override_for_testkit(move |_| {
            serde_json::from_value(result.clone())
                .map_err(|error| format!("test execution result should deserialize: {error}"))
        })
    }

    /// Script a sync execution result from the incoming plan.
    pub fn with_execution_runtime_sync_override_for_testkit<F>(mut self, override_fn: F) -> Self
    where
        F: Fn(&ExecutionPlan) -> Result<ExecutionResult, String> + Send + Sync + 'static,
    {
        let plan_override = Arc::new(override_fn);
        let candidate_override = Arc::clone(&plan_override);
        self.sync_execution_runtime =
            Arc::new(crate::execution_runtime::sync::ClosureSyncExecutionRuntime(
                Arc::new(move |plan: &ExecutionPlan| {
                    candidate_override(plan).map_err(crate::GatewayError::Internal)
                }),
            ));
        self.testkit_sync_execution_plan_override =
            Some(crate::state::SyncPlanOverride(Arc::new(move |plan| {
                plan_override(plan).map_err(crate::GatewayError::Internal)
            })));
        self.execution_runtime_override_base_url = Some("testkit-execution-runtime".to_string());
        self
    }

    /// Script a stream response from the incoming plan. Returning `None` lets
    /// the normal in-process path run; `Some(Err(_))` is a transport failure.
    pub fn with_execution_runtime_stream_override_for_testkit<F>(mut self, override_fn: F) -> Self
    where
        F: for<'a> Fn(
                &'a ExecutionPlan,
            )
                -> Option<Result<Option<axum::http::Response<axum::body::Body>>, String>>
            + Send
            + Sync
            + 'static,
    {
        self.stream_remote_runtime = Arc::new(
            crate::execution_runtime::stream::ClosureStreamExecutionRuntime::new(move |request| {
                override_fn(request.plan)
                    .map(|result| result.map_err(crate::GatewayError::Internal))
            }),
        );
        self.execution_runtime_override_base_url = Some("testkit-execution-runtime".to_string());
        self
    }

    /// Install an execution runtime that always reports a transport failure.
    /// Useful for exercising local miss/failure paths without an HTTP mock.
    pub fn with_unavailable_execution_runtime_for_testkit(mut self) -> Self {
        self.sync_execution_runtime =
            Arc::new(crate::execution_runtime::sync::ClosureSyncExecutionRuntime(
                Arc::new(|_plan: &ExecutionPlan| {
                    Err(crate::GatewayError::Internal(
                        "test execution runtime unavailable".to_string(),
                    ))
                }),
            ));
        self.stream_remote_runtime = Arc::new(
            crate::execution_runtime::stream::ClosureStreamExecutionRuntime::new(|_request| {
                Some(Err(crate::GatewayError::Internal(
                    "test stream execution runtime unavailable".to_string(),
                )))
            }),
        );
        self.execution_runtime_override_base_url =
            Some("testkit-execution-runtime-unavailable".to_string());
        self
    }

    /// Force auth-wallet adjustment to fail for one user.
    pub fn with_auth_wallet_adjustment_error_for_testkit(mut self, user_id: &str) -> Self {
        self.auth_wallet_adjustment_error_for_tests = Some(user_id.to_string());
        self
    }

    /// Force auth-wallet lookup to fail for one user.
    pub fn with_auth_wallet_lookup_error_for_testkit(mut self, user_id: &str) -> Self {
        self.auth_wallet_lookup_error_for_tests = Some(user_id.to_string());
        self
    }

    /// Force batch failure-record writes to fail for one user.
    pub fn with_auth_wallet_batch_failure_record_error_for_testkit(
        mut self,
        user_id: &str,
    ) -> Self {
        self.auth_wallet_batch_failure_record_error_for_tests = Some(user_id.to_string());
        self
    }

    /// Enable the usage runtime for integration scenarios.
    pub fn with_usage_runtime_for_testkit(
        mut self,
        config: aether_usage_runtime::UsageRuntimeConfig,
    ) -> Self {
        self.usage_runtime = Arc::new(
            aether_usage_runtime::UsageRuntime::new(config)
                .expect("usage runtime config should build"),
        );
        self
    }

    /// Use the compressed Codex catalog freshness/retry windows the app's own
    /// `cfg(test)` scenarios use.
    ///
    /// Integration builds do not set `cfg(test)`, so without this opt-in the
    /// catalog serves from the production five-minute freshness window and a
    /// scenario that waits for a stale refresh would hang instead of exchanging
    /// an ETag.
    pub fn with_compressed_codex_catalog_timings_for_testkit(mut self) -> Self {
        self.codex_catalog_timings_override =
            Some(aether_model_fetch::CodexCatalogTimings::for_tests());
        self
    }

    /// Use the compressed local `/v1/models` read deadlines the app's own
    /// `cfg(test)` scenarios use.
    ///
    /// Integration builds do not set `cfg(test)`, so a scenario that stalls a
    /// repository and expects the local models route to fall back would wait
    /// for the production deadline instead of the compressed one.
    pub fn with_compressed_models_route_timings_for_testkit(mut self) -> Self {
        self.models_route_timings_override =
            Some(aether_public_catalog::models::ModelsRouteTimings::for_tests());
        self
    }

    /// Whether the Codex catalog runtime can resolve a transport snapshot for
    /// the given provider/endpoint/key triple.
    ///
    /// The transport snapshot type is private to the app, so integration
    /// scenarios assert reachability through this boolean probe.
    pub async fn has_codex_catalog_transport_snapshot_for_testkit(
        &self,
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
    ) -> Result<bool, String> {
        <Self as crate::model_fetch::CodexCatalogRuntime>::read_codex_catalog_transport_snapshot(
            self,
            provider_id,
            endpoint_id,
            key_id,
        )
        .await
        .map(|snapshot| snapshot.is_some())
    }

    /// Admin global-model update through the gateway state so the same routing
    /// cache invalidation the admin API performs is applied.
    pub async fn update_admin_global_model_for_testkit(
        &self,
        record: &aether_data_contracts::repository::global_models::UpdateAdminGlobalModelRecord,
    ) -> Result<bool, String> {
        self.update_admin_global_model(record)
            .await
            .map(|updated| updated.is_some())
            .map_err(|error| error.to_string())
    }

    /// Point Turnstile siteverify at an in-process endpoint.
    ///
    /// Production hardcodes Cloudflare's URL; the app's own `cfg(test)` build
    /// overrides it the same way so siteverify behavior can be exercised
    /// without network access.
    pub fn with_turnstile_siteverify_url_for_testkit(mut self, url: &str) -> Self {
        self.turnstile_siteverify_url_override = Some(url.trim().to_string());
        self
    }

    /// Compress the Turnstile siteverify timeout so a stalled in-process
    /// endpoint trips the production timeout branch deterministically.
    pub fn with_turnstile_siteverify_timeout_for_testkit(mut self, timeout: Duration) -> Self {
        self.turnstile_siteverify_timeout_override = Some(timeout);
        self
    }

    /// Install a scripted OAuth refresh coordinator for integration fixtures.
    ///
    /// The gateway's own suite builds a coordinator with
    /// `LocalOAuthRefreshCoordinator::with_adapters_for_tests`; integration
    /// builds need an explicit setter because the field is private.
    pub fn with_oauth_refresh_coordinator_for_testkit(
        mut self,
        coordinator: aether_provider_transport::LocalOAuthRefreshCoordinator,
    ) -> Self {
        self.oauth_refresh = Arc::new(coordinator);
        self
    }

    /// Register a loopback provider-token URL for integration fixtures.
    ///
    /// The app's own suite uses the `#[cfg(test)]`-only
    /// `with_provider_oauth_token_url_for_tests`; an integration build needs an
    /// explicit setter because the field is private.
    pub fn with_provider_oauth_token_url_for_testkit(
        self,
        provider_type: &str,
        token_url: impl Into<String>,
    ) -> Self {
        self.provider_oauth_token_url_overrides
            .lock()
            .expect("provider oauth token url overrides should lock")
            .insert(provider_type.trim().to_ascii_lowercase(), token_url.into());
        self
    }

    /// Seed the process-local admin-monitoring cache-affinity store.
    ///
    /// The app's own suite seeds `#[cfg(test)]`-only
    /// `with_admin_monitoring_cache_affinity_entry_for_tests`; an integration
    /// build reaches the same store through this public setter.
    pub fn with_admin_monitoring_cache_affinity_entry_for_testkit(
        self,
        cache_key: &str,
        payload: serde_json::Value,
    ) -> Self {
        self.with_admin_monitoring_cache_affinity_entry_for_tests(cache_key, payload)
    }

    /// Seed the process-local admin-monitoring Redis keyspace stand-in.
    ///
    /// The app's own suite seeds `#[cfg(test)]`-only
    /// `with_admin_monitoring_redis_key_for_tests`; an integration build
    /// reaches the same store through this public setter.
    pub fn with_admin_monitoring_redis_key_for_testkit(
        self,
        cache_key: &str,
        payload: serde_json::Value,
    ) -> Self {
        self.with_admin_monitoring_redis_key_for_tests(cache_key, payload)
    }

    /// Read the seeded admin-monitoring cache-affinity store, as
    /// `(raw_key, raw_value)` pairs.
    pub fn list_admin_monitoring_cache_affinity_entries_for_testkit(
        &self,
    ) -> Vec<(String, String)> {
        self.list_admin_monitoring_cache_affinity_entries_for_tests()
    }

    /// Read the seeded admin-monitoring Redis keyspace stand-in.
    pub fn list_admin_monitoring_redis_keys_for_testkit(&self) -> Vec<String> {
        self.list_admin_monitoring_redis_keys_for_tests()
    }

    /// Seed users into the testkit auth-user store.
    ///
    /// The unit-test build keeps a `#[cfg(test)]` auth-user store that its
    /// `with_auth_users_for_tests` seeding writes to, and the active-admin
    /// count reads from that store rather than the data layer. An integration
    /// build has no such store, so this setter is its public equivalent: user
    /// lookups and [`AppState::count_active_admin_users`] consult it first,
    /// while the data layer still supplies the administrator identity and
    /// sessions that the production admin gate resolves.
    pub fn with_auth_users_for_testkit<I>(mut self, users: I) -> Self
    where
        I: IntoIterator<Item = aether_data_contracts::repository::users::StoredUserAuthRecord>,
    {
        let store = self
            .auth_user_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(HashMap::new())));
        let mut guard = store.lock().expect("auth user store should lock");
        for user in users {
            guard.insert(user.id.clone(), user);
        }
        drop(guard);
        self
    }

    /// Declare that auth-user writes are unavailable on this fixture.
    ///
    /// Production derives the write capability from the configured data
    /// backends; an in-memory user reader always answers the read capability
    /// and has no equivalent probe. Scenarios exercising the read-only admin
    /// response therefore state the write capability explicitly.
    pub fn without_auth_user_write_capability_for_testkit(mut self) -> Self {
        self.auth_user_write_capability_override = Some(false);
        self
    }
}
