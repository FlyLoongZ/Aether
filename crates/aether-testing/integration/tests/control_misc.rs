//! Migrated from the gateway crate's private `tests::control` scenarios.
//!
//! The gateway's own suite relied on `#[cfg(test)]` administrator identity and
//! private state helpers; these scenarios drive the real admin routes over HTTP
//! through a spawned gateway and seed the fixture administrator into the data
//! layer the production admin gate reads.

mod control_misc_support;
mod adaptive {
    use std::sync::{Arc, Mutex};

    use aether_data_contracts::repository::provider_catalog::{
        ProviderCatalogReadRepository, StoredProviderCatalogKey,
    };
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use axum::body::Body;
    use axum::routing::any;
    use axum::{extract::Request, Router};
    use http::StatusCode;
    use serde_json::json;

    use crate::control_misc_support::*;
    use aether_gateway_data::GatewayDataState;

    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0).expect("valid test instant")
    }

    fn adaptive_repository_with_keys(
        keys: Vec<StoredProviderCatalogKey>,
    ) -> Arc<InMemoryProviderCatalogReadRepository> {
        Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            vec![],
            keys,
        ))
    }

    async fn assert_adaptive_route_returns_local_503(
        data_state: aether_gateway_data::GatewayDataState,
        method: http::Method,
        path: &str,
        body: Option<serde_json::Value>,
        expected_message: &str,
    ) {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/{*path}",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(data_state));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let mut request = reqwest::Client::new()
            .request(method, format!("{gateway_url}{path}"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.expect("request should succeed");

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["error"]["message"], expected_message);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    const ADAPTIVE_DATA_UNAVAILABLE_MESSAGE: &str = "Admin adaptive data unavailable";

    #[tokio::test]
    async fn gateway_handles_admin_adaptive_keys_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/{*path}",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let mut adaptive_key =
            sample_key("key-adaptive", "provider-openai", "openai:chat", "sk-test");
        adaptive_key.rpm_limit = None;
        adaptive_key.learned_rpm_limit = Some(17);
        adaptive_key.concurrent_429_count = Some(2);
        adaptive_key.rpm_429_count = Some(1);

        let mut fixed_key = sample_key("key-fixed", "provider-openai", "openai:chat", "sk-fixed");
        fixed_key.rpm_limit = Some(9);
        fixed_key.learned_rpm_limit = Some(11);

        let repository = adaptive_repository_with_keys(vec![adaptive_key, fixed_key]);

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!("{gateway_url}/api/admin/adaptive/keys"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        let items = payload.as_array().expect("items should be an array");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], "key-adaptive");
        assert_eq!(items[0]["is_adaptive"], true);
        assert_eq!(items[0]["effective_limit"], 17);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_adaptive_summary_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/{*path}",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let mut first_key = sample_key("key-a", "provider-openai", "openai:chat", "sk-a");
        first_key.rpm_limit = None;
        first_key.concurrent_429_count = Some(2);
        first_key.rpm_429_count = Some(3);
        first_key.adjustment_history = Some(json!([
            {"timestamp": "2026-03-28T15:00:00Z", "delta": 2},
            {"timestamp": "2026-03-28T14:00:00Z", "delta": -1}
        ]));

        let mut second_key = sample_key("key-b", "provider-openai", "openai:chat", "sk-b");
        second_key.rpm_limit = None;
        second_key.concurrent_429_count = Some(1);
        second_key.rpm_429_count = Some(1);
        second_key.adjustment_history = Some(json!([
            {"timestamp": "2026-03-28T16:00:00Z", "delta": 1}
        ]));

        let repository = adaptive_repository_with_keys(vec![first_key, second_key]);

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!("{gateway_url}/api/admin/adaptive/summary"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["total_adaptive_keys"], 2);
        assert_eq!(payload["total_concurrent_429_errors"], 3);
        assert_eq!(payload["total_rpm_429_errors"], 4);
        assert_eq!(payload["total_adjustments"], 3);
        assert_eq!(payload["recent_adjustments"][0]["key_id"], "key-b");
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_adaptive_keys_returns_service_unavailable_when_disabled() {
        assert_adaptive_route_returns_local_503(
            aether_gateway_data::GatewayDataState::disabled(),
            http::Method::GET,
            "/api/admin/adaptive/keys",
            None,
            ADAPTIVE_DATA_UNAVAILABLE_MESSAGE,
        )
        .await;
    }

    #[tokio::test]
    async fn gateway_handles_admin_adaptive_mode_returns_service_unavailable_without_writer() {
        let mut adaptive_key =
            sample_key("key-adaptive", "provider-openai", "openai:chat", "sk-test");
        adaptive_key.rpm_limit = None;
        let repository = adaptive_repository_with_keys(vec![adaptive_key]);

        assert_adaptive_route_returns_local_503(
            aether_gateway_data::GatewayDataState::with_provider_catalog_reader_for_tests(
                repository,
            ),
            http::Method::PATCH,
            "/api/admin/adaptive/keys/key-adaptive/mode",
            Some(json!({ "enabled": false, "fixed_limit": 20 })),
            ADAPTIVE_DATA_UNAVAILABLE_MESSAGE,
        )
        .await;
    }

    #[tokio::test]
    async fn gateway_handles_admin_adaptive_stats_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/{*path}",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let mut key = sample_key("key-openai", "provider-openai", "openai:chat", "sk-test");
        key.rpm_limit = None;
        key.learned_rpm_limit = Some(12);
        key.concurrent_429_count = Some(2);
        key.rpm_429_count = Some(1);
        key.last_429_at = Some(ts(1_711_111_111));
        key.last_429_type = Some("rpm".to_string());
        key.adjustment_history = Some(json!([
            {"timestamp": "2026-03-28T14:00:00Z", "delta": 2}
        ]));
        key.status_snapshot = Some(json!({
            "learning_confidence": 0.9,
            "enforcement_active": true,
            "observation_count": 8,
            "header_observation_count": 3,
            "latest_upstream_limit": 15
        }));
        let repository = adaptive_repository_with_keys(vec![key]);

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/adaptive/keys/key-openai/stats"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["adaptive_mode"], true);
        assert_eq!(payload["effective_limit"], 12);
        assert_eq!(payload["learning_confidence"], 0.9);
        assert_eq!(payload["latest_upstream_limit"], 15);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_toggles_admin_adaptive_mode_locally_with_trusted_admin_principal() {
        let repository = adaptive_repository_with_keys({
            let mut key = sample_key("key-openai", "provider-openai", "openai:chat", "sk-test");
            key.rpm_limit = None;
            key.learned_rpm_limit = Some(18);
            vec![key]
        });

        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(Arc::clone(&repository)),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .patch(format!(
                "{gateway_url}/api/admin/adaptive/keys/key-openai/mode"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({ "enabled": false, "fixed_limit": 12 }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["is_adaptive"], false);
        assert_eq!(payload["rpm_limit"], 12);

        let updated = repository
            .list_keys_by_ids(&["key-openai".to_string()])
            .await
            .expect("repository query should succeed");
        assert_eq!(updated[0].rpm_limit, Some(12));

        gateway_handle.abort();
    }

    #[tokio::test]
    async fn gateway_sets_admin_adaptive_limit_locally_with_trusted_admin_principal() {
        let repository = adaptive_repository_with_keys({
            let mut key = sample_key("key-openai", "provider-openai", "openai:chat", "sk-test");
            key.rpm_limit = None;
            vec![key]
        });

        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(Arc::clone(&repository)),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .patch(format!(
                "{gateway_url}/api/admin/adaptive/keys/key-openai/limit?limit=9"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["rpm_limit"], 9);
        assert_eq!(payload["is_adaptive"], false);

        let updated = repository
            .list_keys_by_ids(&["key-openai".to_string()])
            .await
            .expect("repository query should succeed");
        assert_eq!(updated[0].rpm_limit, Some(9));

        gateway_handle.abort();
    }

    #[tokio::test]
    async fn gateway_resets_admin_adaptive_learning_locally_with_trusted_admin_principal() {
        let repository = adaptive_repository_with_keys({
            let mut key = sample_key("key-openai", "provider-openai", "openai:chat", "sk-test");
            key.rpm_limit = None;
            key.learned_rpm_limit = Some(18);
            key.concurrent_429_count = Some(2);
            key.rpm_429_count = Some(1);
            key.last_429_at = Some(ts(1_711_111_111));
            key.last_429_type = Some("rpm".to_string());
            key.adjustment_history = Some(json!([
                {"timestamp": "2026-03-28T14:00:00Z", "delta": 2}
            ]));
            vec![key]
        });

        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(Arc::clone(&repository)),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .delete(format!(
                "{gateway_url}/api/admin/adaptive/keys/key-openai/learning"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["message"], "学习状态已重置");

        let updated = repository
            .list_keys_by_ids(&["key-openai".to_string()])
            .await
            .expect("repository query should succeed");
        assert_eq!(updated[0].learned_rpm_limit, None);
        assert_eq!(updated[0].concurrent_429_count, Some(0));
        assert_eq!(updated[0].rpm_429_count, Some(0));
        assert_eq!(updated[0].adjustment_history, None);

        gateway_handle.abort();
    }
}
mod provider_strategy {
    use std::sync::{Arc, Mutex};

    use aether_data_contracts::repository::provider_catalog::ProviderCatalogReadRepository;
    use aether_data_contracts::repository::usage::StoredProviderUsageWindow;
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use aether_data_memory::usage::InMemoryUsageReadRepository;
    use axum::body::Body;
    use axum::routing::any;
    use axum::{extract::Request, Router};
    use http::{Method, StatusCode};
    use serde_json::json;

    use crate::control_misc_support::*;
    use aether_gateway_data::GatewayDataState;

    async fn assert_provider_strategy_route_returns_local_503(
        data_state: GatewayDataState,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
        expected_message: &str,
    ) {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/{*path}",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(data_state));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let mut request = reqwest::Client::new()
            .request(method, format!("{gateway_url}{path}"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.expect("request should succeed");

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["error"]["message"], expected_message);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    const PROVIDER_STRATEGY_DATA_UNAVAILABLE_MESSAGE: &str =
        "Admin provider strategy data unavailable";
    const PROVIDER_STRATEGY_STATS_DATA_UNAVAILABLE_MESSAGE: &str =
        "Admin provider strategy stats data unavailable";

    fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0).expect("valid test instant")
    }

    #[tokio::test]
    async fn gateway_handles_admin_provider_strategy_list_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/provider-strategy/strategies",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state());
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/provider-strategy/strategies"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["total"], 1);
        assert_eq!(payload["strategies"][0]["name"], "sticky_priority");
        assert_eq!(payload["strategies"][0]["priority"], 110);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_provider_strategy_billing_locally_returns_service_unavailable_when_disabled(
    ) {
        assert_provider_strategy_route_returns_local_503(
            aether_gateway_data::GatewayDataState::disabled(),
            Method::PUT,
            "/api/admin/provider-strategy/providers/provider-openai/billing",
            Some(json!({
                "billing_type": "monthly_quota",
                "monthly_quota_usd": 100.0,
                "quota_reset_day": 30,
                "quota_last_reset_at": "2024-03-21T00:00:00Z",
                "quota_expires_at": "2024-04-21T00:00:00Z",
                "rpm_limit": 20,
                "provider_priority": 5
            })),
            PROVIDER_STRATEGY_DATA_UNAVAILABLE_MESSAGE,
        )
        .await;
    }

    #[tokio::test]
    async fn gateway_handles_admin_provider_strategy_stats_locally_returns_service_unavailable_without_usage_reader(
    ) {
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            vec![],
            vec![],
        ));
        let catalog_reader: Arc<dyn ProviderCatalogReadRepository> =
            provider_catalog_repository.clone();
        assert_provider_strategy_route_returns_local_503(
            aether_gateway_data::GatewayDataState::with_provider_catalog_reader_for_tests(
                catalog_reader,
            ),
            Method::GET,
            "/api/admin/provider-strategy/providers/provider-openai/stats?hours=1",
            None,
            PROVIDER_STRATEGY_STATS_DATA_UNAVAILABLE_MESSAGE,
        )
        .await;
    }

    #[tokio::test]
    async fn gateway_handles_admin_provider_strategy_quota_locally_returns_service_unavailable_without_writer(
    ) {
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            vec![],
            vec![],
        ));
        let catalog_reader: Arc<dyn ProviderCatalogReadRepository> =
            provider_catalog_repository.clone();
        assert_provider_strategy_route_returns_local_503(
            aether_gateway_data::GatewayDataState::with_provider_catalog_reader_for_tests(
                catalog_reader,
            ),
            Method::DELETE,
            "/api/admin/provider-strategy/providers/provider-openai/quota",
            None,
            PROVIDER_STRATEGY_DATA_UNAVAILABLE_MESSAGE,
        )
        .await;
    }
    #[tokio::test]
    async fn gateway_updates_admin_provider_strategy_billing_locally_with_trusted_admin_principal()
    {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/provider-strategy/providers/provider-openai/billing",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![
                sample_provider("provider-openai", "openai", 7).with_billing_fields(
                    Some("pay_as_you_go".to_string()),
                    None,
                    Some(12.5),
                    Some(9),
                    Some(ts(1_711_000_000)),
                    None,
                ),
            ],
            vec![],
            vec![],
        ));

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(Arc::clone(
                &provider_catalog_repository,
            )),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .put(format!(
                "{gateway_url}/api/admin/provider-strategy/providers/provider-openai/billing"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({
                "billing_type": "monthly_quota",
                "monthly_quota_usd": 50.0,
                "quota_last_reset_at": "2026-03-01T00:00:00Z",
                "quota_expires_at": "2026-04-01T00:00:00Z"
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["provider"]["id"], "provider-openai");
        assert_eq!(payload["provider"]["billing_type"], "monthly_quota");
        assert_eq!(payload["provider"]["provider_priority"], 100);

        let updated = provider_catalog_repository
            .list_providers_by_ids(&["provider-openai".to_string()])
            .await
            .expect("provider query should succeed");
        assert_eq!(updated[0].billing_type.as_deref(), Some("monthly_quota"));
        assert_eq!(updated[0].monthly_quota_usd, Some(50.0));
        assert_eq!(updated[0].monthly_used_usd, Some(12.5));
        assert_eq!(updated[0].quota_reset_day, Some(30));
        assert_eq!(updated[0].provider_priority, 100);
        assert_eq!(updated[0].quota_last_reset_at, Some(ts(1_772_323_200)));
        assert_eq!(updated[0].quota_expires_at, Some(ts(1_775_001_600)));
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_syncs_admin_provider_strategy_monthly_usage_from_reset_window_locally() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/provider-strategy/providers/provider-openai/billing",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![
                sample_provider("provider-openai", "openai", 7).with_billing_fields(
                    Some("pay_as_you_go".to_string()),
                    None,
                    Some(12.5),
                    Some(9),
                    Some(ts(1_711_000_000)),
                    None,
                ),
            ],
            vec![],
            vec![],
        ));
        let usage_repository = Arc::new(
            InMemoryUsageReadRepository::default().with_provider_usage_windows(vec![
                StoredProviderUsageWindow::new(
                    "provider-openai".to_string(),
                    ts(1_772_236_799),
                    8,
                    7,
                    1,
                    100.0,
                    9.99,
                )
                .expect("window should build"),
                StoredProviderUsageWindow::new(
                    "provider-openai".to_string(),
                    ts(1_772_323_200),
                    5,
                    5,
                    0,
                    110.0,
                    1.25,
                )
                .expect("window should build"),
                StoredProviderUsageWindow::new(
                    "provider-openai".to_string(),
                    ts(1_772_409_600),
                    6,
                    5,
                    1,
                    150.0,
                    0.75,
                )
                .expect("window should build"),
            ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_and_usage_reader_for_tests(
                Arc::clone(&provider_catalog_repository),
                Arc::clone(&usage_repository),
            ),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .put(format!(
                "{gateway_url}/api/admin/provider-strategy/providers/provider-openai/billing"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({
                "billing_type": "monthly_quota",
                "monthly_quota_usd": 50.0,
                "quota_last_reset_at": "2026-03-01T00:00:00Z",
                "quota_expires_at": "2026-04-01T00:00:00Z"
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);

        let updated = provider_catalog_repository
            .list_providers_by_ids(&["provider-openai".to_string()])
            .await
            .expect("provider query should succeed");
        assert_eq!(updated[0].monthly_used_usd, Some(2.0));
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_reads_admin_provider_strategy_stats_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/provider-strategy/providers/provider-openai/stats",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![
                sample_provider("provider-openai", "openai", 7).with_billing_fields(
                    Some("monthly_quota".to_string()),
                    Some(80.0),
                    Some(12.5),
                    Some(30),
                    Some(ts(1_711_000_000)),
                    Some(ts(1_774_966_400)),
                ),
            ],
            vec![],
            vec![],
        ));
        let usage_repository = Arc::new(
            InMemoryUsageReadRepository::default().with_provider_usage_windows(vec![
                StoredProviderUsageWindow::new(
                    "provider-openai".to_string(),
                    ts(1_700_000_000),
                    10,
                    9,
                    1,
                    120.0,
                    1.25,
                )
                .expect("window should build"),
                StoredProviderUsageWindow::new(
                    "provider-openai".to_string(),
                    ts(1_700_003_600),
                    6,
                    5,
                    1,
                    180.0,
                    0.75,
                )
                .expect("window should build"),
            ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_and_usage_reader_for_tests(
                Arc::clone(&provider_catalog_repository),
                Arc::clone(&usage_repository),
            ),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
            "{gateway_url}/api/admin/provider-strategy/providers/provider-openai/stats?hours=999999"
        ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["provider_id"], "provider-openai");
        assert_eq!(payload["provider_name"], "openai");
        assert_eq!(payload["billing_info"]["billing_type"], "monthly_quota");
        assert_eq!(payload["billing_info"]["monthly_quota_usd"], 80.0);
        assert_eq!(payload["billing_info"]["monthly_used_usd"], 12.5);
        assert_eq!(payload["billing_info"]["quota_remaining_usd"], 67.5);
        assert_eq!(payload["usage_stats"]["total_requests"], 16);
        assert_eq!(payload["usage_stats"]["successful_requests"], 14);
        assert_eq!(payload["usage_stats"]["failed_requests"], 2);
        assert_eq!(payload["usage_stats"]["success_rate"], 0.875);
        assert_eq!(payload["usage_stats"]["avg_response_time_ms"], 150.0);
        assert_eq!(payload["usage_stats"]["total_cost_usd"], 2.0);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_rounds_admin_provider_strategy_stats_total_cost_locally() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/provider-strategy/providers/provider-openai/stats",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![
                sample_provider("provider-openai", "openai", 7).with_billing_fields(
                    Some("monthly_quota".to_string()),
                    Some(80.0),
                    Some(12.5),
                    Some(30),
                    Some(ts(1_711_000_000)),
                    Some(ts(1_774_966_400)),
                ),
            ],
            vec![],
            vec![],
        ));
        let usage_repository = Arc::new(
            InMemoryUsageReadRepository::default().with_provider_usage_windows(vec![
                StoredProviderUsageWindow::new(
                    "provider-openai".to_string(),
                    ts(1_700_000_000),
                    2,
                    2,
                    0,
                    120.0,
                    1.23456,
                )
                .expect("window should build"),
            ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_and_usage_reader_for_tests(
                Arc::clone(&provider_catalog_repository),
                Arc::clone(&usage_repository),
            ),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
            "{gateway_url}/api/admin/provider-strategy/providers/provider-openai/stats?hours=999999"
        ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["usage_stats"]["total_cost_usd"], 1.2346);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }
}

mod ldap {
    use std::sync::{Arc, Mutex};

    use aether_data_contracts::repository::auth_modules::StoredOAuthProviderModuleConfig;
    use aether_data_memory::auth_modules::InMemoryAuthModuleReadRepository;
    use axum::body::Body;
    use axum::routing::any;
    use axum::{extract::Request, Router};
    use http::StatusCode;
    use serde_json::json;

    use crate::control_misc_support::*;
    use aether_gateway_data::GatewayDataState;

    #[tokio::test]
    async fn gateway_handles_admin_ldap_config_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/ldap/config",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let auth_module_repository = Arc::new(InMemoryAuthModuleReadRepository::seed(
            Vec::<StoredOAuthProviderModuleConfig>::new(),
            Some(sample_ldap_module_config()),
        ));

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_auth_module_repository_for_tests(auth_module_repository)
                    .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!("{gateway_url}/api/admin/ldap/config"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        let status = response.status();
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(status, StatusCode::OK, "payload={payload}");
        assert_eq!(payload["server_url"], "ldaps://ldap.example.com");
        assert_eq!(payload["bind_dn"], "cn=admin,dc=example,dc=com");
        assert_eq!(payload["base_dn"], "dc=example,dc=com");
        assert_eq!(payload["has_bind_password"], json!(true));
        assert_eq!(payload["user_search_filter"], "(uid={username})");
        assert_eq!(payload["username_attr"], "uid");
        assert_eq!(payload["email_attr"], "mail");
        assert_eq!(payload["display_name_attr"], "displayName");
        assert_eq!(payload["is_enabled"], json!(true));
        assert_eq!(payload["is_exclusive"], json!(false));
        assert_eq!(payload["use_starttls"], json!(true));
        assert_eq!(payload["connect_timeout"], json!(10));
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_updates_admin_ldap_config_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/ldap/config",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let auth_module_repository = Arc::new(InMemoryAuthModuleReadRepository::seed(
            Vec::<StoredOAuthProviderModuleConfig>::new(),
            Some(sample_ldap_module_config()),
        ));

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_auth_module_repository_for_tests(auth_module_repository)
                    .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let client = reqwest::Client::new();
        let update_response = client
            .put(format!("{gateway_url}/api/admin/ldap/config"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({
                "server_url": "mockldap://ldap.internal.example.com",
                "bind_dn": "cn=svc,dc=example,dc=com",
                "bind_password": "secret123",
                "base_dn": "ou=people,dc=example,dc=com",
                "user_search_filter": "(uid={username})",
                "username_attr": "uid",
                "email_attr": "mail",
                "display_name_attr": "cn",
                "is_enabled": true,
                "is_exclusive": false,
                "use_starttls": false,
                "connect_timeout": 20
            }))
            .send()
            .await
            .expect("update request should succeed");

        let status = update_response.status();
        let update_payload: serde_json::Value = update_response
            .json()
            .await
            .expect("json body should parse");
        assert_eq!(status, StatusCode::OK, "payload={update_payload}");
        assert_eq!(update_payload["message"], "LDAP配置更新成功");

        let get_response = client
            .get(format!("{gateway_url}/api/admin/ldap/config"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        let status = get_response.status();
        let payload: serde_json::Value = get_response.json().await.expect("json body should parse");
        assert_eq!(status, StatusCode::OK, "payload={payload}");
        assert_eq!(
            payload["server_url"],
            "mockldap://ldap.internal.example.com"
        );
        assert_eq!(payload["bind_dn"], "cn=svc,dc=example,dc=com");
        assert_eq!(payload["base_dn"], "ou=people,dc=example,dc=com");
        assert_eq!(payload["display_name_attr"], "cn");
        assert_eq!(payload["has_bind_password"], json!(true));
        assert_eq!(payload["connect_timeout"], json!(20));
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_tests_admin_ldap_connection_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/ldap/test",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let auth_module_repository = Arc::new(InMemoryAuthModuleReadRepository::default());

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_auth_module_repository_for_tests(auth_module_repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/api/admin/ldap/test"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({
                "server_url": "mockldap://ldap.example.com",
                "bind_dn": "cn=admin,dc=example,dc=com",
                "bind_password": "secret123",
                "base_dn": "dc=example,dc=com",
                "use_starttls": false,
                "connect_timeout": 10
            }))
            .send()
            .await
            .expect("request should succeed");

        let status = response.status();
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(status, StatusCode::OK, "payload={payload}");
        assert_eq!(payload["success"], json!(true));
        assert_eq!(payload["message"], "连接成功");
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_rejects_ldap_filter_and_attribute_injection_on_admin_update() {
        let auth_module_repository = Arc::new(InMemoryAuthModuleReadRepository::seed(
            Vec::<StoredOAuthProviderModuleConfig>::new(),
            Some(sample_ldap_module_config()),
        ));
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_auth_module_repository_for_tests(auth_module_repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();

        for (search_filter, username_attr, expected_detail) in [
            (
                "(uid={username})(objectClass=*)",
                "uid",
                "搜索过滤器格式无效",
            ),
            (
                "(uid={username})",
                "uid)(|(objectClass=*)",
                "用户名属性必须是有效的 LDAP 属性名称",
            ),
        ] {
            let response = client
                .put(format!("{gateway_url}/api/admin/ldap/config"))
                .bearer_auth(test_admin_access_token())
                .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
                .json(&json!({
                    "server_url": "mockldap://ldap.internal.example.com",
                    "bind_dn": "cn=svc,dc=example,dc=com",
                    "bind_password": "secret123",
                    "base_dn": "ou=people,dc=example,dc=com",
                    "user_search_filter": search_filter,
                    "username_attr": username_attr,
                    "email_attr": "mail",
                    "display_name_attr": "cn",
                    "is_enabled": true,
                    "is_exclusive": false,
                    "use_starttls": false,
                    "connect_timeout": 20
                }))
                .send()
                .await
                .expect("invalid LDAP update should complete locally");

            let status = response.status();
            let payload: serde_json::Value = response.json().await.expect("json body should parse");
            assert_eq!(status, StatusCode::BAD_REQUEST, "payload={payload}");
            assert!(
                payload["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains(expected_detail)),
                "payload={payload}"
            );
        }

        gateway_handle.abort();
    }
}

mod gemini_files {
    use aether_data_contracts::repository::gemini_file_mappings::GeminiFileMappingReadRepository;
    use aether_data_contracts::repository::provider_catalog::{
        StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
    };
    use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
    use aether_data_memory::gemini_file_mappings::InMemoryGeminiFileMappingRepository;
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use axum::body::to_bytes;
    use axum::routing::any;
    use axum::{extract::Request, Router};
    use http::StatusCode;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    use crate::control_misc_support::*;
    use aether_contracts::headers::TRACE_ID_HEADER;
    use aether_gateway_data::GatewayDataState;
    use aether_testkit::SpawnedServer;

    #[derive(Debug, Clone)]
    struct SeenAdminGeminiUploadExecution {
        key_id: String,
        method: String,
        url: String,
        auth_header_value: String,
        content_type: String,
        body_bytes: Vec<u8>,
    }

    fn sample_admin_gemini_provider() -> StoredProviderCatalogProvider {
        sample_provider("provider-gemini-admin-1", "gemini", 10).with_transport_fields(
            true,
            false,
            false,
            None,
            Some(2),
            None,
            Some(20.0),
            None,
            None,
        )
    }

    fn sample_admin_gemini_endpoint(base_url: &str) -> StoredProviderCatalogEndpoint {
        StoredProviderCatalogEndpoint::new(
            "endpoint-gemini-admin-1".to_string(),
            "provider-gemini-admin-1".to_string(),
            "gemini:generate_content".to_string(),
            Some("gemini".to_string()),
            Some("chat".to_string()),
            true,
        )
        .expect("endpoint should build")
        .with_transport_fields(
            base_url.to_string(),
            None,
            None,
            Some(2),
            None,
            None,
            None,
            None,
        )
        .expect("endpoint transport should build")
    }

    fn sample_admin_gemini_key(id: &str, name: &str, secret: &str) -> StoredProviderCatalogKey {
        StoredProviderCatalogKey::new(
            id.to_string(),
            "provider-gemini-admin-1".to_string(),
            name.to_string(),
            "api_key".to_string(),
            Some(json!({"gemini_files": true})),
            true,
        )
        .expect("key should build")
        .with_transport_fields(
            Some(json!(["gemini:generate_content"])),
            seal_catalog_api_key("provider-gemini-admin-1", id, secret),
            None,
            None,
            Some(json!({"gemini:generate_content": 1})),
            None,
            None,
            None,
            None,
        )
        .expect("key transport should build")
    }

    fn build_admin_gemini_upload_multipart(
        boundary: &str,
        file_name: &str,
        mime_type: &str,
        body: &[u8],
    ) -> Vec<u8> {
        let mut payload = Vec::new();
        payload.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: {mime_type}\r\n\r\n"
        )
        .as_bytes(),
    );
        payload.extend_from_slice(body);
        payload.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        payload
    }

    /// In-process stand-in for the Gemini Files resumable-upload endpoint.
    ///
    /// The admin upload path executes its plan through the direct upstream HTTP
    /// runtime (it does not consult the scripted sync runtime), so this scenario
    /// points the endpoint base URL at a loopback stub that records the real plan
    /// request and answers like the provider.
    async fn start_admin_gemini_upload_upstream() -> (
        String,
        SpawnedServer,
        Arc<Mutex<Vec<SeenAdminGeminiUploadExecution>>>,
    ) {
        let seen = Arc::new(Mutex::new(Vec::<SeenAdminGeminiUploadExecution>::new()));
        let seen_clone = Arc::clone(&seen);
        let router = Router::new().route(
            "/upload/v1beta/files",
            any(move |request: Request| {
                let seen_inner = Arc::clone(&seen_clone);
                async move {
                    let (parts, body) = request.into_parts();
                    let body_bytes = to_bytes(body, usize::MAX)
                        .await
                        .expect("gemini upload body should read")
                        .to_vec();
                    let auth_header_value = parts
                        .headers
                        .get("x-goog-api-key")
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default()
                        .to_string();
                    let failed = auth_header_value == "sk-admin-gemini-fail";
                    let key_id = match auth_header_value.as_str() {
                        "sk-admin-gemini-ok" => "key-gemini-admin-ok",
                        "sk-admin-gemini-fail" => "key-gemini-admin-fail",
                        other => panic!("unexpected gemini upload key: {other}"),
                    }
                    .to_string();
                    seen_inner.lock().expect("mutex should lock").push(
                        SeenAdminGeminiUploadExecution {
                            key_id,
                            method: parts.method.as_str().to_string(),
                            url: parts.uri.to_string(),
                            content_type: parts
                                .headers
                                .get("content-type")
                                .and_then(|value| value.to_str().ok())
                                .unwrap_or_default()
                                .to_string(),
                            auth_header_value,
                            body_bytes,
                        },
                    );
                    if failed {
                        (
                            StatusCode::TOO_MANY_REQUESTS,
                            axum::Json(json!({"error": {"message": "quota exceeded"}})),
                        )
                    } else {
                        (
                            StatusCode::OK,
                            axum::Json(json!({"file": {"name": "files/admin-upload-ok"}})),
                        )
                    }
                }
            }),
        );
        let (base_url, server) = start_server(router).await;
        (base_url, server, seen)
    }

    #[tokio::test]
    async fn gateway_uploads_admin_gemini_file_locally_with_trusted_admin_principal() {
        let (upstream_base_url, _upstream_server, seen_execution_runtime) =
            start_admin_gemini_upload_upstream().await;

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_admin_gemini_provider()],
            vec![sample_admin_gemini_endpoint(&upstream_base_url)],
            vec![
                sample_admin_gemini_key("key-gemini-admin-ok", "ok-key", "sk-admin-gemini-ok"),
                sample_admin_gemini_key(
                    "key-gemini-admin-fail",
                    "fail-key",
                    "sk-admin-gemini-fail",
                ),
            ],
        ));
        let gemini_file_mapping_repository =
            Arc::new(InMemoryGeminiFileMappingRepository::default());
        let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
        let data_state =
            GatewayDataState::with_request_candidate_and_gemini_file_mapping_repository_for_tests(
                request_candidate_repository,
                Arc::clone(&gemini_file_mapping_repository),
            )
            .attach_provider_catalog_repository_for_tests(Arc::clone(&provider_catalog_repository))
            .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY);

        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(data_state));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let boundary = "----AetherAdminGeminiUploadBoundary";
        let upload_body = build_admin_gemini_upload_multipart(
            boundary,
            "admin-upload.txt",
            "text/plain",
            b"admin-upload-body",
        );
        let response = reqwest::Client::new()
        .post(format!(
            "{gateway_url}/api/admin/gemini-files/upload?key_ids=key-gemini-admin-ok,key-gemini-admin-fail"
        ))
        .bearer_auth(test_admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .header(
            http::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header(TRACE_ID_HEADER, "trace-admin-gemini-upload-123")
        .body(upload_body)
        .send()
        .await
        .expect("request should succeed");

        let status = response.status();
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(status, StatusCode::OK, "payload={payload}");
        assert_eq!(payload["display_name"], "admin-upload.txt");
        assert_eq!(payload["mime_type"], "text/plain");
        assert_eq!(payload["size_bytes"], json!(17));
        assert_eq!(payload["success_count"], json!(1), "payload={payload}");
        assert_eq!(payload["fail_count"], json!(1));
        assert_eq!(payload["results"].as_array().map(Vec::len), Some(2));
        assert_eq!(payload["results"][0]["key_id"], "key-gemini-admin-ok");
        assert_eq!(payload["results"][0]["key_name"], "ok-key");
        assert_eq!(payload["results"][0]["success"], json!(true));
        assert_eq!(payload["results"][0]["file_name"], "files/admin-upload-ok");
        assert_eq!(payload["results"][0]["error"], serde_json::Value::Null);
        assert_eq!(payload["results"][1]["key_id"], "key-gemini-admin-fail");
        assert_eq!(payload["results"][1]["key_name"], "fail-key");
        assert_eq!(payload["results"][1]["success"], json!(false));
        assert_eq!(payload["results"][1]["file_name"], serde_json::Value::Null);
        assert_eq!(payload["results"][1]["error"], "quota exceeded");

        let seen_requests = seen_execution_runtime
            .lock()
            .expect("mutex should lock")
            .clone();
        assert_eq!(seen_requests.len(), 2);
        for request in &seen_requests {
            assert_eq!(request.method, "POST");
            assert_eq!(request.url, "/upload/v1beta/files?uploadType=resumable");
            assert_eq!(request.content_type, "text/plain");
            assert_eq!(request.body_bytes, b"admin-upload-body");
        }
        let seen_by_key_id = seen_requests
            .iter()
            .map(|request| (request.key_id.as_str(), request))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(
            seen_by_key_id
                .get("key-gemini-admin-ok")
                .expect("ok request should exist")
                .auth_header_value,
            "sk-admin-gemini-ok"
        );
        assert_eq!(
            seen_by_key_id
                .get("key-gemini-admin-fail")
                .expect("fail request should exist")
                .auth_header_value,
            "sk-admin-gemini-fail"
        );

        let stored_mapping = gemini_file_mapping_repository
            .find_by_file_name("files/admin-upload-ok")
            .await
            .expect("mapping lookup should succeed")
            .expect("mapping should exist");
        assert_eq!(stored_mapping.key_id, "key-gemini-admin-ok");
        assert_eq!(stored_mapping.user_id, None);
        assert_eq!(
            stored_mapping.display_name.as_deref(),
            Some("admin-upload.txt")
        );
        assert_eq!(stored_mapping.mime_type.as_deref(), Some("text/plain"));
        assert!(gemini_file_mapping_repository
            .find_by_file_name("files/admin-upload-fail")
            .await
            .expect("mapping lookup should succeed")
            .is_none());
        gateway_handle.abort();
    }
}

mod referrals {
    use crate::control_misc_support::*;
    use http::StatusCode;

    #[tokio::test]
    async fn admin_referral_reads_fail_explicitly_without_database() {
        let (url, handle) = start_server(build_router_with_state(admin_state())).await;
        for path in [
            "/api/admin/referrals/overview",
            "/api/admin/referral-rewards/reward-1",
            "/api/admin/referral-rewards?pending_reversal=true&limit=20&offset=20",
        ] {
            let response = reqwest::Client::new()
                .get(format!("{url}{path}"))
                .bearer_auth(test_admin_access_token())
                .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE, "{path}");
            let body: serde_json::Value = response.json().await.unwrap();
            assert!(body.get("stats").is_none());
            assert!(body["detail"].as_str().unwrap().contains("unavailable"));
        }
        handle.abort();
    }

    #[tokio::test]
    async fn admin_referral_reads_reject_invalid_debt_filter() {
        let (url, handle) = start_server(build_router_with_state(admin_state())).await;
        let response = reqwest::Client::new()
            .get(format!(
                "{url}/api/admin/referral-rewards?pending_reversal=invalid"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        handle.abort();
    }

    #[tokio::test]
    async fn admin_referral_reads_reject_non_admin_principal() {
        let (url, handle) = start_server(build_router_with_state(admin_state())).await;
        for path in [
            "/api/admin/referrals/overview",
            "/api/admin/referral-rewards/reward-1",
        ] {
            let response = reqwest::Client::new()
                .get(format!("{url}{path}"))
                .send()
                .await
                .unwrap();
            assert!(
                matches!(
                    response.status(),
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
                ),
                "{path}: {}",
                response.status()
            );
        }
        handle.abort();
    }
}
