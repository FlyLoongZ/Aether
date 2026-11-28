//! `impl ModelHost for AppState`: the single place that says this process is the
//! model host. [`GatewayError::into_contract_error`] is the only conversion that
//! preserves `Client { status }`, and the fully-qualified `AppState::x(self, …)` form
//! is deliberate: `AppState` has inherent methods with the same names.
//!
//! [`ModelHost`] extends [`ProviderHost`](aether_domain_provider::host::ProviderHost),
//! so the shared capabilities are already in `handlers/admin/provider/mod.rs`;
//! neither trait can collide, since each is implemented once.
//!
//! `external_models_source_allows_insecure_target` answers `cfg!(test)` here on
//! purpose: inside `aether-admin-model` that would answer for the wrong test build,
//! which the gateway's tests never enable.

use std::future::Future;

use aether_admin_model::host::ModelHost;
use aether_contracts::{ContractError, ProxySnapshot};
use aether_data_contracts::repository::global_models::{
    CreateAdminGlobalModelRecord, StoredAdminGlobalModel, UpdateAdminGlobalModelRecord,
};
use aether_scheduler_core::SchedulerOrderingConfig;
use serde_json::Value;

use crate::{AppState, GatewayError};

impl ModelHost for AppState {
    fn system_default_routing_ordering_config<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Option<SchedulerOrderingConfig>, ContractError>> + Send + 'a
    {
        async move {
            crate::state::routing_profiles::read_system_default_routing_ordering_config(self)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn upsert_system_config_json_value<'a>(
        &'a self,
        key: &'a str,
        value: &'a Value,
        description: Option<&'a str>,
    ) -> impl Future<Output = Result<Value, ContractError>> + Send + 'a {
        async move {
            AppState::upsert_system_config_json_value(self, key, value, description)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn resolve_admin_proxy_node_snapshot<'a>(
        &'a self,
        node_id: Option<&'a str>,
    ) -> impl Future<Output = Option<ProxySnapshot>> + Send + 'a {
        async move { AppState::resolve_admin_proxy_node_snapshot(self, node_id).await }
    }

    fn create_admin_global_model<'a>(
        &'a self,
        record: &'a CreateAdminGlobalModelRecord,
    ) -> impl Future<Output = Result<Option<StoredAdminGlobalModel>, ContractError>> + Send + 'a
    {
        async move {
            AppState::create_admin_global_model(self, record)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn update_admin_global_model<'a>(
        &'a self,
        record: &'a UpdateAdminGlobalModelRecord,
    ) -> impl Future<Output = Result<Option<StoredAdminGlobalModel>, ContractError>> + Send + 'a
    {
        async move {
            AppState::update_admin_global_model(self, record)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn delete_admin_global_model<'a>(
        &'a self,
        global_model_id: &'a str,
    ) -> impl Future<Output = Result<bool, ContractError>> + Send + 'a {
        async move {
            AppState::delete_admin_global_model(self, global_model_id)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn external_models_source_allows_insecure_target(&self) -> bool {
        cfg!(any(test, feature = "testkit"))
    }
}

/// The two external-cache tests that need a real `AppState`: each stands up a
/// loopback upstream and a built gateway state, which a crate-side test would have to
/// reimplement along with `AppState::execute_execution_runtime_sync_plan`.
#[cfg(test)]
mod external_models_tests {
    use aether_admin_model::external_cache::{
        read_admin_external_models_cache, set_admin_external_models_source_url_for_tests,
    };
    use axum::routing::get;
    use axum::{Json, Router};
    use serde_json::json;

    use crate::admin_api::AdminAppState;
    use crate::test_support::start_server;
    use crate::AppState;

    #[tokio::test]
    async fn read_external_models_fetches_remote_payload_when_cache_missing() {
        let upstream = Router::new().route(
            "/api.json",
            get(|| async {
                Json(json!({
                    "openai": {
                        "name": "OpenAI",
                        "models": {
                            "gpt-5": {
                                "name": "GPT-5"
                            }
                        }
                    }
                }))
            }),
        );
        let (upstream_url, upstream_handle) = start_server(upstream).await;
        let _guard =
            set_admin_external_models_source_url_for_tests(&format!("{upstream_url}/api.json"));

        let state = AppState::new().expect("gateway should build");
        let payload =
            read_admin_external_models_cache(&AdminAppState::new(&state), "external-models-test")
                .await
                .expect("external models read should succeed")
                .expect("payload should be fetched");

        assert_eq!(payload["openai"]["official"], json!(true));
        assert_eq!(payload["openai"]["models"]["gpt-5"]["name"], json!("GPT-5"));

        upstream_handle.abort();
    }

    #[tokio::test]
    async fn direct_external_models_fetch_does_not_follow_redirects() {
        let upstream = Router::new()
            .route(
                "/redirect",
                get(|| async { axum::response::Redirect::temporary("/api.json") }),
            )
            .route(
                "/api.json",
                get(|| async {
                    Json(json!({
                        "openai": {
                            "name": "redirected payload",
                            "models": {}
                        }
                    }))
                }),
            );
        let (upstream_url, upstream_handle) = start_server(upstream).await;
        let _guard =
            set_admin_external_models_source_url_for_tests(&format!("{upstream_url}/redirect"));

        let state = AppState::new().expect("gateway should build");
        let payload = read_admin_external_models_cache(
            &AdminAppState::new(&state),
            "external-models-redirect",
        )
        .await
        .expect("external models read should not fail");

        assert!(payload.is_none(), "redirected payload must not be accepted");
        upstream_handle.abort();
    }
}
