use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use aether_contracts::{ExecutionPlan, ExecutionResult};
use aether_data_contracts::repository::candidates::RequestCandidateReadRepository;
use aether_data_contracts::repository::provider_catalog::ProviderCatalogReadRepository;
use aether_data_contracts::repository::usage::{UsageReadRepository, UsageRepository};

use super::{AppState, FrontdoorRuntimeGuardConfig, GatewayDataState};

impl AppState {
    pub(crate) fn with_data_state_for_tests(mut self, data_state: GatewayDataState) -> Self {
        // Request-execution fixtures provide candidate and provider data but
        // bypass the production startup bootstrap that creates the enabled
        // system-default routing group. Keep those isolated states aligned
        // with the real gateway contract while leaving intentionally disabled
        // or routing-only fixtures untouched.
        let data_state = if data_state.has_minimal_candidate_selection_reader()
            && data_state.has_provider_catalog_reader()
            && !data_state.has_routing_group_reader()
            && !data_state.has_routing_group_writer()
        {
            data_state.with_system_default_routing_group_for_tests()
        } else {
            data_state
        };
        self.replace_data_state(Arc::new(data_state));
        self.request_candidate_queue = None;
        self
    }

    pub(crate) fn without_request_candidate_queue_for_tests(mut self) -> Self {
        self.request_candidate_queue = None;
        self
    }

    pub(crate) fn with_frontdoor_runtime_guard_config_for_tests(
        mut self,
        config: FrontdoorRuntimeGuardConfig,
    ) -> Self {
        self.frontdoor_runtime_guards = Arc::new(config);
        self
    }

    pub(crate) fn with_request_candidate_data_reader_for_tests(
        mut self,
        repository: Arc<dyn RequestCandidateReadRepository>,
    ) -> Self {
        self.replace_data_state(Arc::new(
            GatewayDataState::with_request_candidate_reader_for_tests(repository),
        ));
        self
    }

    pub(crate) fn with_decision_trace_data_readers_for_tests(
        mut self,
        request_candidate_repository: Arc<dyn RequestCandidateReadRepository>,
        provider_catalog_repository: Arc<dyn ProviderCatalogReadRepository>,
    ) -> Self {
        self.replace_data_state(Arc::new(
            GatewayDataState::with_decision_trace_readers_for_tests(
                request_candidate_repository,
                provider_catalog_repository,
            ),
        ));
        self
    }

    pub(crate) fn with_request_audit_data_readers_for_tests(
        mut self,
        auth_api_key_repository: Arc<
            dyn aether_data_contracts::repository::auth::AuthApiKeyReadRepository,
        >,
        request_candidate_repository: Arc<dyn RequestCandidateReadRepository>,
        provider_catalog_repository: Arc<dyn ProviderCatalogReadRepository>,
        usage_repository: Arc<dyn UsageReadRepository>,
    ) -> Self {
        self.replace_data_state(Arc::new(
            GatewayDataState::with_request_audit_readers_for_tests(
                auth_api_key_repository,
                request_candidate_repository,
                provider_catalog_repository,
                usage_repository,
            ),
        ));
        self
    }

    pub(crate) fn with_auth_api_key_data_reader_for_tests(
        mut self,
        repository: Arc<dyn aether_data_contracts::repository::auth::AuthApiKeyReadRepository>,
    ) -> Self {
        self.replace_data_state(Arc::new(
            GatewayDataState::with_auth_api_key_reader_for_tests(repository),
        ));
        self
    }

    pub(crate) fn with_usage_data_reader_for_tests(
        mut self,
        repository: Arc<dyn UsageReadRepository>,
    ) -> Self {
        self.replace_data_state(Arc::new(GatewayDataState::with_usage_reader_for_tests(
            repository,
        )));
        self
    }

    pub(crate) fn with_usage_data_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: UsageRepository + 'static,
    {
        self.replace_data_state(Arc::new(GatewayDataState::with_usage_repository_for_tests(
            repository,
        )));
        self
    }

    pub(crate) fn with_usage_runtime_for_tests(
        mut self,
        config: aether_usage_runtime::UsageRuntimeConfig,
    ) -> Self {
        self.usage_runtime = Arc::new(
            aether_usage_runtime::UsageRuntime::new(config)
                .expect("usage runtime config should build"),
        );
        self
    }

    pub(crate) fn with_execution_runtime_sync_override_for_tests<F>(
        mut self,
        override_fn: F,
    ) -> Self
    where
        F: Fn(&ExecutionPlan) -> Result<ExecutionResult, crate::GatewayError>
            + Send
            + Sync
            + 'static,
    {
        self.sync_execution_runtime = Arc::new(
            crate::execution_runtime::sync::ClosureSyncExecutionRuntime(Arc::new(override_fn)),
        );
        self
    }

    pub(crate) fn with_execution_runtime_stream_override_for_tests<F>(
        mut self,
        override_fn: F,
    ) -> Self
    where
        F: for<'a> Fn(
                crate::execution_runtime::stream::StreamRemoteRequest<'a>,
            ) -> Option<
                Result<
                    Option<axum::http::Response<axum::body::Body>>,
                    crate::GatewayError,
                >,
            > + Send
            + Sync
            + 'static,
    {
        // The legacy remote-runtime mock also toggled the test-only execution
        // runtime override marker, which keeps non-POST local execution paths
        // routable and records pending usage eagerly. Scripted stream runtimes
        // need the same test-mode behavior without an HTTP server.
        self.execution_runtime_override_base_url = Some("scripted-execution-runtime".to_string());
        self.stream_remote_runtime = Arc::new(
            crate::execution_runtime::stream::ClosureStreamExecutionRuntime::new(override_fn),
        );
        self
    }

    pub(crate) fn with_oauth_refresh_coordinator_for_tests(
        mut self,
        coordinator: aether_provider_transport::LocalOAuthRefreshCoordinator,
    ) -> Self {
        self.oauth_refresh = Arc::new(coordinator);
        self
    }



    pub(crate) fn with_auth_users_for_tests<I>(mut self, users: I) -> Self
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


    pub(crate) fn with_auth_wallets_for_tests<I>(mut self, wallets: I) -> Self
    where
        I: IntoIterator<Item = aether_data_contracts::repository::wallet::StoredWalletSnapshot>,
    {
        let store = self
            .auth_wallet_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(HashMap::new())));
        let mut guard = store.lock().expect("auth wallet store should lock");
        for wallet in wallets {
            guard.insert(wallet.id.clone(), wallet);
        }
        drop(guard);
        self
    }







    pub(crate) fn with_admin_wallet_refunds_for_tests<I>(mut self, refunds: I) -> Self
    where
        I: IntoIterator<Item = crate::AdminWalletRefundRecord>,
    {
        let store = self
            .admin_wallet_refund_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(HashMap::new())));
        let mut guard = store.lock().expect("admin wallet refund store should lock");
        for refund in refunds {
            guard.insert(refund.id.clone(), refund);
        }
        drop(guard);
        self
    }





    pub(crate) fn with_admin_monitoring_cache_affinity_entry_for_tests(
        mut self,
        cache_key: &str,
        payload: serde_json::Value,
    ) -> Self {
        let store = self
            .admin_monitoring_cache_affinity_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(HashMap::new())));
        store
            .lock()
            .expect("admin monitoring cache affinity store should lock")
            .insert(cache_key.to_string(), payload.to_string());
        self
    }

    pub(crate) fn list_admin_monitoring_cache_affinity_entries_for_tests(
        &self,
    ) -> Vec<(String, String)> {
        self.admin_monitoring_cache_affinity_store
            .as_ref()
            .map(|store| {
                store
                    .lock()
                    .expect("admin monitoring cache affinity store should lock")
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn remove_admin_monitoring_cache_affinity_entries_for_tests(
        &self,
        raw_keys: &[String],
    ) -> usize {
        let Some(store) = self.admin_monitoring_cache_affinity_store.as_ref() else {
            return 0;
        };
        let mut guard = store
            .lock()
            .expect("admin monitoring cache affinity store should lock");
        raw_keys
            .iter()
            .filter(|raw_key| guard.remove(raw_key.as_str()).is_some())
            .count()
    }

    pub(crate) fn with_admin_monitoring_redis_key_for_tests(
        mut self,
        cache_key: &str,
        payload: serde_json::Value,
    ) -> Self {
        let store = self
            .admin_monitoring_redis_key_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(HashMap::new())));
        store
            .lock()
            .expect("admin monitoring redis key store should lock")
            .insert(cache_key.to_string(), payload.to_string());
        self
    }

    pub(crate) fn list_admin_monitoring_redis_keys_for_tests(&self) -> Vec<String> {
        self.admin_monitoring_redis_key_store
            .as_ref()
            .map(|store| {
                store
                    .lock()
                    .expect("admin monitoring redis key store should lock")
                    .keys()
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn remove_admin_monitoring_redis_keys_for_tests(
        &self,
        raw_keys: &[String],
    ) -> usize {
        let Some(store) = self.admin_monitoring_redis_key_store.as_ref() else {
            return 0;
        };
        let mut guard = store
            .lock()
            .expect("admin monitoring redis key store should lock");
        raw_keys
            .iter()
            .filter(|raw_key| guard.remove(raw_key.as_str()).is_some())
            .count()
    }

    pub(crate) fn with_auth_user_model_capability_settings_for_tests(
        mut self,
        user_id: &str,
        settings: serde_json::Value,
    ) -> Self {
        let store = self
            .auth_user_model_capability_store
            .get_or_insert_with(|| Arc::new(StdMutex::new(HashMap::new())));
        store
            .lock()
            .expect("auth user model capability store should lock")
            .insert(user_id.to_string(), settings);
        self
    }

    pub(crate) fn with_provider_oauth_token_url_for_tests(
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
}
