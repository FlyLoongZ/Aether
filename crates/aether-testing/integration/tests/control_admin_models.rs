//! Migrated from the gateway crate's private `tests::control` scenarios.
//!
//! The gateway's own suite relied on `#[cfg(test)]` administrator identity and
//! private state helpers; these scenarios drive the real admin routes over HTTP
//! through a spawned gateway and seed the fixture administrator into the data
//! layer the production admin gate reads.

mod control_misc_support;
mod global {
    use std::sync::{Arc, Mutex};

    use aether_data_contracts::repository::global_models::{
        AdminProviderModelListQuery, GlobalModelReadRepository,
    };
    use aether_data_memory::global_models::InMemoryGlobalModelReadRepository;
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use axum::body::Body;
    use axum::routing::any;
    use axum::{extract::Request, Router};
    use http::StatusCode;
    use serde_json::json;

    use crate::control_misc_support::*;
    use aether_gateway_data::GatewayDataState;

    const ADMIN_GLOBAL_MODELS_DATA_UNAVAILABLE_DETAIL: &str = "Admin global model data unavailable";
    const ADMIN_MODEL_CATALOG_DATA_UNAVAILABLE_DETAIL: &str =
        "Admin model catalog data unavailable";

    #[tokio::test]
    async fn gateway_handles_admin_global_models_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let mut gpt41 = sample_admin_global_model("global-gpt-4.1", "gpt-4.1", "GPT 4.1");
        gpt41.usage_count = 7;
        let mut gpt41_anthropic = sample_admin_provider_model(
            "model-anthropic-gpt41",
            "provider-anthropic",
            "global-gpt-4.1",
            "gpt-4.1-anthropic",
        );
        gpt41_anthropic.is_available = false;
        let mut gpt41_google = sample_admin_provider_model(
            "model-google-gpt41",
            "provider-google",
            "global-gpt-4.1",
            "gpt-4.1-google",
        );
        gpt41_google.is_available = false;
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![
                    sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
                    gpt41,
                ])
                .with_admin_provider_models(vec![
                    sample_admin_provider_model(
                        "model-openai-gpt5",
                        "provider-openai",
                        "global-gpt-5",
                        "gpt-5-upstream",
                    ),
                    sample_admin_provider_model(
                        "model-openai-gpt41",
                        "provider-openai",
                        "global-gpt-4.1",
                        "gpt-4.1-upstream",
                    ),
                    gpt41_anthropic,
                    gpt41_google,
                ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::disabled()
                    .with_global_model_repository_for_tests(global_model_repository),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/models/global?skip=0&limit=20"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["total"], 2);
        assert_eq!(
            payload["models"].as_array().expect("models array")[0]["name"],
            "gpt-4.1"
        );
        assert_eq!(payload["models"][0]["provider_count"], 3);
        assert_eq!(payload["models"][0]["active_provider_count"], 1);
        assert_eq!(payload["models"][0]["usage_count"], 7);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_global_models_locally_with_local_503_when_reader_unavailable() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let (state, access_token) = admin_state_with_issued_access_token(
            GatewayDataState::disabled(),
            "device-admin-models-503",
        );
        let gateway = build_router_with_state(state);
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/models/global?is_active=true&limit=1000"
            ))
            .header("authorization", format!("Bearer {access_token}"))
            .header("x-client-device-id", "device-admin-models-503")
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(
            payload["detail"],
            ADMIN_GLOBAL_MODELS_DATA_UNAVAILABLE_DETAIL
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_global_models_locally_with_bearer_admin_session() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![
                    sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
                    sample_admin_global_model("global-gpt-4.1", "gpt-4.1", "GPT 4.1"),
                ])
                .with_admin_provider_models(vec![
                    sample_admin_provider_model(
                        "model-openai-gpt5",
                        "provider-openai",
                        "global-gpt-5",
                        "gpt-5-upstream",
                    ),
                    sample_admin_provider_model(
                        "model-openai-gpt41",
                        "provider-openai",
                        "global-gpt-4.1",
                        "gpt-4.1-upstream",
                    ),
                ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let (state, access_token) = admin_state_with_issued_access_token(
            GatewayDataState::disabled()
                .with_global_model_repository_for_tests(global_model_repository),
            "device-admin-models",
        );
        let gateway = build_router_with_state(state);
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/models/global?is_active=true&limit=1000"
            ))
            .header("authorization", format!("Bearer {access_token}"))
            .header("x-client-device-id", "device-admin-models")
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["total"], 2);
        assert_eq!(
            payload["models"].as_array().expect("models array")[0]["name"],
            "gpt-4.1"
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_returns_service_unavailable_for_admin_global_models_without_global_model_reader(
    ) {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global",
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
                "{gateway_url}/api/admin/models/global?is_active=true&limit=1000"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(
            payload["detail"],
            ADMIN_GLOBAL_MODELS_DATA_UNAVAILABLE_DETAIL
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_global_model_detail_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global/global-gpt-5",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let mut global_model = sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5");
        global_model.usage_count = 7;
        let mut anthropic_model = sample_admin_provider_model(
            "model-anthropic-gpt5",
            "provider-anthropic",
            "global-gpt-5",
            "gpt-5-anthropic",
        );
        anthropic_model.is_available = false;
        let mut google_model = sample_admin_provider_model(
            "model-google-gpt5",
            "provider-google",
            "global-gpt-5",
            "gpt-5-google",
        );
        google_model.is_available = false;
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![global_model])
                .with_admin_provider_models(vec![
                    sample_admin_provider_model(
                        "model-openai-gpt5",
                        "provider-openai",
                        "global-gpt-5",
                        "gpt-5-upstream",
                    ),
                    anthropic_model,
                    google_model,
                ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::disabled()
                    .with_global_model_repository_for_tests(global_model_repository),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/models/global/global-gpt-5"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["id"], "global-gpt-5");
        assert_eq!(payload["provider_count"], 3);
        assert_eq!(payload["active_provider_count"], 1);
        assert_eq!(payload["usage_count"], 7);
        assert_eq!(payload["total_models"], 3);
        assert_eq!(payload["total_providers"], 3);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_model_catalog_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/catalog",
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
                sample_provider("provider-openai", "openai", 10),
                sample_provider("provider-anthropic", "anthropic", 20),
            ],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![
                    sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
                    sample_admin_global_model("global-claude-4", "claude-4", "Claude 4"),
                ])
                .with_admin_provider_models(vec![
                    sample_admin_provider_model(
                        "model-openai-gpt5",
                        "provider-openai",
                        "global-gpt-5",
                        "gpt-5-upstream",
                    ),
                    sample_admin_provider_model(
                        "model-anthropic-claude4",
                        "provider-anthropic",
                        "global-claude-4",
                        "claude-4-upstream",
                    ),
                ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!("{gateway_url}/api/admin/models/catalog"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["total"], 2);
        assert_eq!(payload["models"].as_array().expect("models array").len(), 2);
        assert_eq!(payload["models"][0]["global_model_name"], "claude-4");
        assert_eq!(
            payload["models"][0]["providers"][0]["provider_name"],
            "anthropic"
        );
        assert_eq!(
            payload["models"][0]["providers"][0]["target_model"],
            "claude-4-upstream"
        );
        assert_eq!(
            payload["models"][0]["capabilities"]["supports_function_calling"],
            true
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn admin_global_models_include_embedding_capability() {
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

        let mut global_model = sample_admin_global_model(
            "global-embedding-small",
            "text-embedding-3-small",
            "Text Embedding 3 Small",
        );
        global_model.supported_capabilities = Some(json!(["embedding"]));
        global_model.config = Some(json!({
            "api_formats": ["openai:embedding"],
            "dimensions": 1536,
            "model_type": "embedding"
        }));
        let mut provider_model = sample_admin_provider_model(
            "model-openai-embedding-small",
            "provider-openai",
            "global-embedding-small",
            "text-embedding-3-small",
        );
        provider_model.provider_model_mappings = Some(json!([{
            "name": "text-embedding-3-small",
            "priority": 1,
            "api_formats": ["openai:embedding"]
        }]));
        provider_model.config = Some(json!({
            "api_formats": ["openai:embedding"],
            "dimensions": 1536,
            "model_type": "embedding"
        }));
        provider_model.supports_streaming = Some(false);
        provider_model.global_model_name = Some("text-embedding-3-small".to_string());
        provider_model.global_model_display_name = Some("Text Embedding 3 Small".to_string());
        provider_model.global_model_supported_capabilities = Some(json!(["embedding"]));
        provider_model.global_model_config = global_model.config.clone();

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![global_model])
                .with_admin_provider_models(vec![provider_model]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();

        let list_response = client
            .get(format!("{gateway_url}/api/admin/models/global?limit=20"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(list_response.status(), StatusCode::OK);
        let list_payload: serde_json::Value =
            list_response.json().await.expect("json body should parse");
        assert_eq!(
            list_payload["models"][0]["supported_capabilities"],
            json!(["embedding"])
        );
        assert_eq!(
            list_payload["models"][0]["config"]["api_formats"],
            json!(["openai:embedding"])
        );

        let catalog_response = client
            .get(format!("{gateway_url}/api/admin/models/catalog"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(catalog_response.status(), StatusCode::OK);
        let catalog_payload: serde_json::Value = catalog_response
            .json()
            .await
            .expect("json body should parse");
        assert_eq!(
            catalog_payload["models"][0]["capabilities"]["supports_embedding"],
            true
        );
        assert_eq!(
            catalog_payload["models"][0]["providers"][0]["supports_embedding"],
            true
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_returns_service_unavailable_for_admin_global_model_create_without_global_model_writer(
    ) {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(Vec::new()),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::disabled().with_global_model_reader(global_model_repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/api/admin/models/global"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({
                "name": "gpt-5",
                "display_name": "GPT 5"
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(
            payload["detail"],
            ADMIN_GLOBAL_MODELS_DATA_UNAVAILABLE_DETAIL
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_model_catalog_locally_with_local_503_when_readers_unavailable() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/catalog",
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
            .get(format!("{gateway_url}/api/admin/models/catalog"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(
            payload["detail"],
            ADMIN_MODEL_CATALOG_DATA_UNAVAILABLE_DETAIL
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_global_model_routing_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global/global-gpt-5/routing",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let openai_provider = sample_provider("provider-openai", "openai", 10).with_billing_fields(
            Some("subscription".to_string()),
            Some(120.0),
            Some(48.0),
            None,
            None,
            None,
        );
        let alt_provider = sample_provider("provider-alt", "alt", 20).with_billing_fields(
            Some("quota".to_string()),
            Some(50.0),
            Some(12.0),
            None,
            None,
            None,
        );
        let unlinked_provider = sample_provider("provider-unlinked", "shadow", 30)
            .with_billing_fields(
                Some("quota".to_string()),
                Some(30.0),
                Some(6.0),
                None,
                None,
                None,
            );
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![openai_provider, alt_provider, unlinked_provider],
            vec![
                sample_endpoint(
                    "endpoint-openai-chat",
                    "provider-openai",
                    "openai:chat",
                    "https://api.openai.example",
                ),
                sample_endpoint(
                    "endpoint-alt-chat",
                    "provider-alt",
                    "openai:chat",
                    "https://api.alt.example",
                ),
                sample_endpoint(
                    "endpoint-unlinked-chat",
                    "provider-unlinked",
                    "openai:chat",
                    "https://api.shadow.example",
                ),
            ],
            {
                let mut primary_key = sample_bound_key(
                    "key-openai-routing",
                    "provider-openai",
                    "openai:chat",
                    "sk-openai-routing-1234",
                );
                primary_key.name = "primary".to_string();
                primary_key.internal_priority = 30;
                primary_key.global_priority_by_format = Some(json!({"openai:chat": 3}));
                primary_key.allowed_models = Some(json!(["gpt-5"]));
                primary_key.rpm_limit = None;
                primary_key.learned_rpm_limit = Some(77);
                primary_key.cache_ttl_minutes = 9;
                primary_key.health_by_format = Some(json!({
                    "openai:chat": {"health_score": 0.66}
                }));
                primary_key.circuit_breaker_by_format = Some(json!({
                    "openai:chat": {"open": true, "next_probe_at": "2099-03-27T15:00:00Z"}
                }));

                let mut mapped_key = sample_bound_key(
                    "key-alt-routing",
                    "provider-alt",
                    "openai:chat",
                    "sk-alt-routing-5678",
                );
                mapped_key.name = "mapped".to_string();
                mapped_key.internal_priority = 10;
                mapped_key.global_priority_by_format = Some(json!({"openai:chat": 1}));
                mapped_key.allowed_models = Some(json!(["gpt-5-upstream"]));
                mapped_key.rpm_limit = Some(120);

                let mut unlinked_key = sample_bound_key(
                    "key-unlinked-routing",
                    "provider-unlinked",
                    "openai:chat",
                    "sk-unlinked-routing-9999",
                );
                unlinked_key.name = "unlinked".to_string();
                unlinked_key.internal_priority = 40;
                unlinked_key.allowed_models = Some(json!(["gpt-5-upstream-shadow"]));

                vec![primary_key, mapped_key, unlinked_key]
            },
        ));
        let global_model_repository = Arc::new(
        InMemoryGlobalModelReadRepository::seed(Vec::new())
            .with_admin_global_models(vec![{
                let mut global_model = sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5");
                global_model.config =
                    Some(json!({"streaming": true, "vision": false, "model_mappings": ["gpt-5-upstream"]}));
                global_model
            }])
            .with_admin_provider_models(vec![
                sample_admin_provider_model(
                    "model-openai-gpt5",
                    "provider-openai",
                    "global-gpt-5",
                    "gpt-5-upstream",
                ),
                sample_admin_provider_model(
                    "model-alt-gpt5",
                    "provider-alt",
                    "global-gpt-5",
                    "gpt-5-alt",
                ),
            ]),
    );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository)
                .with_system_default_routing_group_for_tests(),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/models/global/global-gpt-5/routing"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["global_model_id"], "global-gpt-5");
        assert_eq!(payload["global_model_name"], "gpt-5");
        assert_eq!(payload["display_name"], "GPT 5");
        assert_eq!(payload["global_model_mappings"], json!(["gpt-5-upstream"]));
        assert_eq!(payload["scheduling_mode"], "cache_affinity");
        assert_eq!(payload["priority_mode"], "provider");
        assert_eq!(payload["total_providers"], 2);
        assert_eq!(payload["active_providers"], 2);

        let providers = payload["providers"].as_array().expect("providers array");
        assert_eq!(providers.len(), 2);
        assert_eq!(providers[0]["id"], "provider-openai");
        assert_eq!(providers[0]["monthly_quota_usd"], 120.0);
        assert_eq!(
            providers[0]["model_mappings"][0]["name"],
            "gpt-5-upstream-alias"
        );

        let openai_endpoints = providers[0]["endpoints"]
            .as_array()
            .expect("endpoints array");
        assert_eq!(openai_endpoints.len(), 1);
        assert_eq!(openai_endpoints[0]["api_format"], "openai:chat");
        let openai_keys = openai_endpoints[0]["keys"].as_array().expect("keys array");
        assert_eq!(openai_keys.len(), 1);
        assert_eq!(openai_keys[0]["name"], "primary");
        assert_eq!(openai_keys[0]["masked_key"], "sk-open***1234");
        assert_eq!(openai_keys[0]["is_adaptive"], true);
        assert_eq!(openai_keys[0]["effective_rpm"], 77);
        assert_eq!(openai_keys[0]["allowed_models"], json!(["gpt-5"]));
        assert_eq!(openai_keys[0]["circuit_breaker_open"], true);
        assert_eq!(
            openai_keys[0]["circuit_breaker_formats"],
            json!(["openai:chat"])
        );
        assert_eq!(openai_keys[0]["next_probe_at"], "2099-03-27T15:00:00Z");

        let alt_endpoints = providers[1]["endpoints"]
            .as_array()
            .expect("endpoints array");
        assert_eq!(alt_endpoints.len(), 1);
        let alt_keys = alt_endpoints[0]["keys"].as_array().expect("keys array");
        assert_eq!(alt_keys.len(), 1);
        assert_eq!(alt_keys[0]["allowed_models"], json!(["gpt-5-upstream"]));

        let whitelist = payload["all_keys_whitelist"]
            .as_array()
            .expect("whitelist array");
        assert_eq!(whitelist.len(), 3);
        assert!(whitelist
            .iter()
            .any(|item| item["key_id"] == "key-openai-routing"));
        assert!(whitelist
            .iter()
            .any(|item| item["key_id"] == "key-alt-routing"));
        assert!(whitelist
            .iter()
            .any(|item| item["key_id"] == "key-unlinked-routing"));
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_global_model_routing_counts_image_provider_keys_by_provider_model_name() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global/global-gpt-image/routing",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let mut image_provider = sample_provider("provider-image", "image", 10);
        image_provider.provider_type = "openai".to_string();
        let xai_provider = sample_provider("provider-xai", "xai", 20);

        let mut image_key = sample_bound_key(
            "key-image-routing",
            "provider-image",
            "openai:image",
            "sk-image-routing-1234",
        );
        image_key.name = "image-account".to_string();
        image_key.allowed_models = Some(json!(["gpt-image-2"]));

        let mut xai_key = sample_bound_key(
            "key-xai-routing",
            "provider-xai",
            "openai:chat",
            "sk-xai-routing-5678",
        );
        xai_key.name = "all".to_string();
        xai_key.allowed_models = Some(json!(["gpt-image-2"]));

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![image_provider, xai_provider],
            vec![
                sample_endpoint(
                    "endpoint-image",
                    "provider-image",
                    "openai:image",
                    "https://api.openai.example",
                ),
                sample_endpoint(
                    "endpoint-xai-chat",
                    "provider-xai",
                    "openai:chat",
                    "https://api.x.ai",
                ),
            ],
            vec![image_key, xai_key],
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![sample_admin_global_model(
                    "global-gpt-image",
                    "GPT-Image-2",
                    "GPT-Image-2",
                )])
                .with_admin_provider_models(vec![
                    sample_admin_provider_model(
                        "model-image-gpt-image",
                        "provider-image",
                        "global-gpt-image",
                        "gpt-image-2",
                    ),
                    sample_admin_provider_model(
                        "model-xai-gpt-image",
                        "provider-xai",
                        "global-gpt-image",
                        "gpt-image-2",
                    ),
                ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/models/global/global-gpt-image/routing"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["global_model_name"], "GPT-Image-2");
        assert_eq!(payload["total_providers"], 2);
        assert_eq!(payload["active_providers"], 2);

        let providers = payload["providers"].as_array().expect("providers array");
        assert_eq!(providers.len(), 2);

        let image_endpoints = providers[0]["endpoints"]
            .as_array()
            .expect("image endpoints array");
        assert_eq!(providers[0]["id"], "provider-image");
        assert_eq!(image_endpoints[0]["api_format"], "openai:image");
        assert_eq!(image_endpoints[0]["total_keys"], 1);
        assert_eq!(image_endpoints[0]["active_keys"], 1);
        assert_eq!(image_endpoints[0]["keys"][0]["name"], "image-account");

        let xai_endpoints = providers[1]["endpoints"]
            .as_array()
            .expect("xai endpoints array");
        assert_eq!(providers[1]["id"], "provider-xai");
        assert_eq!(xai_endpoints[0]["api_format"], "openai:chat");
        assert_eq!(xai_endpoints[0]["total_keys"], 1);
        assert_eq!(xai_endpoints[0]["active_keys"], 1);
        assert_eq!(xai_endpoints[0]["keys"][0]["name"], "all");
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_creates_admin_global_model_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let global_model_repository = Arc::new(InMemoryGlobalModelReadRepository::seed(Vec::new()));

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::disabled()
                    .with_global_model_repository_for_tests(global_model_repository.clone()),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
        .post(format!("{gateway_url}/api/admin/models/global"))
        .bearer_auth(test_admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .json(&json!({
            "name": "gpt-5-pro",
            "display_name": "GPT 5 Pro",
            "default_price_per_request": 0.2,
            "default_tiered_pricing": {
                "tiers": [{
                    "up_to": null,
                    "input_price_per_1m": 8.0,
                    "output_price_per_1m": 24.0
                }]
            },
            "supported_capabilities": ["streaming", "vision", "embedding"],
            "config": {"streaming": true, "api_formats": ["openai:embedding"], "model_type": "embedding"}
        }))
        .send()
        .await
        .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::CREATED);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["name"], "gpt-5-pro");
        assert_eq!(payload["display_name"], "GPT 5 Pro");
        assert_eq!(
            payload["supported_capabilities"],
            json!(["streaming", "vision", "embedding"])
        );
        assert_eq!(
            payload["config"]["api_formats"],
            json!(["openai:embedding"])
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        let created = global_model_repository
            .get_admin_global_model_by_name("gpt-5-pro")
            .await
            .expect("model lookup should succeed")
            .expect("model should exist");
        assert_eq!(created.display_name, "GPT 5 Pro");
        assert_eq!(
            created.supported_capabilities,
            Some(json!(["streaming", "vision", "embedding"]))
        );

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_updates_and_deletes_admin_global_model_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global/global-gpt-5",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_global_models(vec![
                sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
            ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::disabled()
                    .with_global_model_repository_for_tests(global_model_repository.clone()),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let update_response = reqwest::Client::new()
        .patch(format!(
            "{gateway_url}/api/admin/models/global/global-gpt-5"
        ))
        .bearer_auth(test_admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .json(&json!({
            "display_name": "GPT 5 Updated",
            "is_active": false,
            "supported_capabilities": ["embedding"],
            "config": {"streaming": false, "api_formats": ["openai:embedding"], "dimensions": 1536}
        }))
        .send()
        .await
        .expect("request should succeed");

        assert_eq!(update_response.status(), StatusCode::OK);
        let update_payload: serde_json::Value = update_response
            .json()
            .await
            .expect("json body should parse");
        assert_eq!(update_payload["display_name"], "GPT 5 Updated");
        assert_eq!(update_payload["is_active"], false);
        assert_eq!(
            update_payload["supported_capabilities"],
            json!(["embedding"])
        );
        assert_eq!(
            update_payload["config"]["api_formats"],
            json!(["openai:embedding"])
        );

        let delete_response = reqwest::Client::new()
            .delete(format!(
                "{gateway_url}/api/admin/models/global/global-gpt-5"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(delete_response.status(), StatusCode::NO_CONTENT);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        let deleted = global_model_repository
            .get_admin_global_model_by_id("global-gpt-5")
            .await
            .expect("model lookup should succeed");
        assert!(deleted.is_none());

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_batch_deletes_admin_global_models_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global/batch-delete",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_global_models(vec![
                sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
                sample_admin_global_model("global-gpt-4.1", "gpt-4.1", "GPT 4.1"),
            ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::disabled()
                    .with_global_model_repository_for_tests(global_model_repository.clone()),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!(
                "{gateway_url}/api/admin/models/global/batch-delete"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({"ids": ["global-gpt-5", "missing-global-model"]}))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["success_count"], 1);
        assert_eq!(payload["failed"].as_array().expect("failed array").len(), 1);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        let deleted = global_model_repository
            .get_admin_global_model_by_id("global-gpt-5")
            .await
            .expect("model lookup should succeed");
        assert!(deleted.is_none());

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_deletes_admin_global_model_with_bound_provider_models_locally() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global/global-gpt-5",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![sample_admin_global_model(
                    "global-gpt-5",
                    "gpt-5",
                    "GPT 5",
                )])
                .with_admin_provider_models(vec![sample_admin_provider_model(
                    "model-openai-gpt5",
                    "provider-openai",
                    "global-gpt-5",
                    "gpt-5-upstream",
                )]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::disabled()
                    .with_global_model_repository_for_tests(global_model_repository.clone()),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .delete(format!(
                "{gateway_url}/api/admin/models/global/global-gpt-5"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        let deleted = global_model_repository
            .get_admin_global_model_by_id("global-gpt-5")
            .await
            .expect("model lookup should succeed");
        assert!(deleted.is_none());
        let provider_models = global_model_repository
            .list_admin_provider_models(&AdminProviderModelListQuery {
                provider_id: "provider-openai".to_string(),
                is_active: None,
                offset: 0,
                limit: 20,
            })
            .await
            .expect("provider models should read");
        assert!(provider_models.is_empty());

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_assigns_admin_global_model_to_providers_locally_with_trusted_admin_principal()
    {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global/global-gpt-5/assign-to-providers",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_global_models(vec![
                sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
            ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository.clone()),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!(
                "{gateway_url}/api/admin/models/global/global-gpt-5/assign-to-providers"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({
                "provider_ids": ["provider-openai"],
                "create_models": true
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["total_success"], 1);
        assert_eq!(payload["total_errors"], 0);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        let created = global_model_repository
            .list_admin_provider_models(&AdminProviderModelListQuery {
                provider_id: "provider-openai".to_string(),
                is_active: None,
                offset: 0,
                limit: 20,
            })
            .await
            .expect("models should read");
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].global_model_id, "global-gpt-5");

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_global_model_providers_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/global/global-gpt-5/providers",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![sample_admin_global_model(
                    "global-gpt-5",
                    "gpt-5",
                    "GPT 5",
                )])
                .with_admin_provider_models(vec![sample_admin_provider_model(
                    "model-openai-gpt5",
                    "provider-openai",
                    "global-gpt-5",
                    "gpt-5-upstream",
                )]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/models/global/global-gpt-5/providers"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["total"], 1);
        assert_eq!(payload["providers"][0]["provider_name"], "openai");
        assert_eq!(payload["providers"][0]["target_model"], "gpt-5-upstream");
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }
}

mod provider {
    use std::sync::{Arc, Mutex};

    use aether_data_contracts::repository::global_models::{
        AdminProviderModelListQuery, GlobalModelReadRepository,
    };
    use aether_data_memory::global_models::InMemoryGlobalModelReadRepository;
    use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
    use aether_data_memory::quota::InMemoryProviderQuotaRepository;
    use axum::body::Body;
    use axum::routing::any;
    use axum::{extract::Request, Router};
    use http::StatusCode;
    use serde_json::json;

    use crate::control_misc_support::*;
    use aether_gateway_data::GatewayDataState;

    #[tokio::test]
    async fn gateway_handles_admin_provider_models_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/providers/provider-openai/models",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_provider_models(vec![
                sample_admin_provider_model(
                    "model-openai-gpt5",
                    "provider-openai",
                    "global-gpt-5",
                    "gpt-5-upstream",
                ),
            ]),
        );
        let quota_repository = Arc::new(InMemoryProviderQuotaRepository::seed(vec![]));

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_global_model_and_quota_readers_for_tests(
                provider_catalog_repository,
                global_model_repository,
                quota_repository,
            ),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/providers/provider-openai/models?skip=0&limit=20"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        let items = payload.as_array().expect("payload should be an array");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], "model-openai-gpt5");
        assert_eq!(items[0]["provider_id"], "provider-openai");
        assert_eq!(items[0]["global_model_id"], "global-gpt-5");
        assert_eq!(items[0]["provider_model_name"], "gpt-5-upstream");
        assert_eq!(items[0]["global_model_name"], "gpt-5");
        assert_eq!(items[0]["global_model_display_name"], "GPT 5");
        assert_eq!(items[0]["effective_input_price"], 3.0);
        assert_eq!(items[0]["effective_output_price"], 15.0);
        assert_eq!(items[0]["effective_supports_streaming"], true);
        assert!(items[0]["model_test_capabilities"]["openai:image"].is_null());
        assert_eq!(items[0]["created_at"], "2024-03-21T05:46:40Z");
        assert_eq!(items[0]["updated_at"], "2024-03-21T05:48:20Z");
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }
    #[tokio::test]
    async fn gateway_handles_admin_provider_model_detail_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/providers/provider-openai/models/model-openai-gpt5",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_provider_models(vec![
                sample_admin_provider_model(
                    "model-openai-gpt5",
                    "provider-openai",
                    "global-gpt-5",
                    "gpt-5-upstream",
                ),
            ]),
        );
        let quota_repository = Arc::new(InMemoryProviderQuotaRepository::seed(vec![]));

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_global_model_and_quota_readers_for_tests(
                provider_catalog_repository,
                global_model_repository,
                quota_repository,
            ),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/providers/provider-openai/models/model-openai-gpt5"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["id"], "model-openai-gpt5");
        assert_eq!(
            payload["provider_model_mappings"],
            json!([{"name": "gpt-5-upstream-alias", "priority": 1}])
        );
        assert_eq!(
            payload["effective_config"],
            json!({
                "billing": {"currency": "USD", "mode": "local"},
                "provider_hint": "gpt-5-upstream",
                "streaming": true,
                "vision": false
            })
        );
        assert_eq!(payload["effective_supports_vision"], true);
        assert_eq!(payload["effective_supports_image_generation"], false);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }
    #[tokio::test]
    async fn gateway_creates_admin_provider_model_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/providers/provider-openai/models",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_global_models(vec![
                sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
            ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository.clone()),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
        .post(format!(
            "{gateway_url}/api/admin/providers/provider-openai/models"
        ))
        .bearer_auth(test_admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .json(&json!({
            "provider_model_name": "gpt-5-upstream",
            "global_model_id": "global-gpt-5",
            "supports_vision": true,
            "provider_model_mappings": [{"name": "text-embedding-3-small", "priority": 1, "api_formats": ["openai:embedding"]}],
            "config": {"provider_hint": "gpt-5-upstream", "api_formats": ["openai:embedding"], "model_type": "embedding"}
        }))
        .send()
        .await
        .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["provider_id"], "provider-openai");
        assert_eq!(payload["global_model_id"], "global-gpt-5");
        assert_eq!(payload["provider_model_name"], "gpt-5-upstream");
        assert_eq!(payload["effective_supports_vision"], true);
        assert_eq!(payload["effective_supports_embedding"], true);
        assert_eq!(
            payload["provider_model_mappings"][0]["api_formats"],
            json!(["openai:embedding"])
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        let created = global_model_repository
            .list_admin_provider_models(&AdminProviderModelListQuery {
                provider_id: "provider-openai".to_string(),
                is_active: None,
                offset: 0,
                limit: 20,
            })
            .await
            .expect("models should read");
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].provider_model_name, "gpt-5-upstream");
        assert_eq!(
            created[0]
                .config
                .as_ref()
                .and_then(|value| value.get("api_formats")),
            Some(&json!(["openai:embedding"]))
        );

        gateway_handle.abort();
        upstream_handle.abort();
    }
    #[tokio::test]
    async fn gateway_updates_and_deletes_admin_provider_model_locally_with_trusted_admin_principal()
    {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/providers/provider-openai/models/model-openai-gpt5",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![
                    sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
                    sample_admin_global_model("global-gpt-5-mini", "gpt-5-mini", "GPT 5 mini"),
                ])
                .with_admin_provider_models(vec![sample_admin_provider_model(
                    "model-openai-gpt5",
                    "provider-openai",
                    "global-gpt-5",
                    "gpt-5-upstream",
                )]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository.clone()),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let update_response = reqwest::Client::new()
        .patch(format!(
            "{gateway_url}/api/admin/providers/provider-openai/models/model-openai-gpt5"
        ))
        .bearer_auth(test_admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .json(&json!({
            "provider_model_name": "gpt-5-mini-upstream",
            "global_model_id": "global-gpt-5-mini",
            "provider_model_mappings": [{"name": "text-embedding-3-small", "priority": 1, "api_formats": ["openai:embedding"]}],
            "supports_streaming": false,
            "is_available": false,
            "config": {"api_formats": ["openai:embedding"], "model_type": "embedding"}
        }))
        .send()
        .await
        .expect("request should succeed");
        assert_eq!(update_response.status(), StatusCode::OK);
        let update_payload: serde_json::Value = update_response
            .json()
            .await
            .expect("json body should parse");
        assert_eq!(update_payload["provider_model_name"], "gpt-5-mini-upstream");
        assert_eq!(update_payload["global_model_id"], "global-gpt-5-mini");
        assert_eq!(update_payload["is_available"], false);
        assert_eq!(update_payload["effective_supports_embedding"], true);

        let delete_response = reqwest::Client::new()
            .delete(format!(
                "{gateway_url}/api/admin/providers/provider-openai/models/model-openai-gpt5"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(delete_response.status(), StatusCode::OK);
        let delete_payload: serde_json::Value = delete_response
            .json()
            .await
            .expect("json body should parse");
        assert_eq!(
            delete_payload["message"],
            "Model 'gpt-5-mini-upstream' deleted successfully"
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        let models = global_model_repository
            .list_admin_provider_models(&AdminProviderModelListQuery {
                provider_id: "provider-openai".to_string(),
                is_active: None,
                offset: 0,
                limit: 20,
            })
            .await
            .expect("models should read");
        assert!(models.is_empty());

        gateway_handle.abort();
        upstream_handle.abort();
    }
    #[tokio::test]
    async fn gateway_batch_creates_admin_provider_models_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/providers/provider-openai/models/batch",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_global_models(vec![
                sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
                sample_admin_global_model("global-gpt-4.1", "gpt-4.1", "GPT 4.1"),
            ]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository.clone()),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!(
                "{gateway_url}/api/admin/providers/provider-openai/models/batch"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!([
                {"provider_model_name": "gpt-5-upstream", "global_model_id": "global-gpt-5"},
                {"provider_model_name": "gpt-4.1-upstream", "global_model_id": "global-gpt-4.1"}
            ]))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload.as_array().expect("payload array").len(), 2);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }
    #[tokio::test]
    async fn gateway_handles_admin_provider_available_source_models_locally_with_trusted_admin_principal(
    ) {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/providers/provider-openai/available-source-models",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let mut global_model = sample_admin_global_model(
            "global-gpt-5",
            "text-embedding-3-small",
            "Text Embedding 3 Small",
        );
        global_model.supported_capabilities = Some(json!(["embedding"]));
        global_model.config = Some(json!({"api_formats": ["openai:embedding"]}));
        let mut primary_model = sample_admin_provider_model(
            "model-openai-gpt5",
            "provider-openai",
            "global-gpt-5",
            "text-embedding-3-small",
        );
        primary_model.global_model_name = Some("text-embedding-3-small".to_string());
        primary_model.global_model_display_name = Some("Text Embedding 3 Small".to_string());
        primary_model.global_model_supported_capabilities = Some(json!(["embedding"]));
        primary_model.global_model_config = Some(json!({"api_formats": ["openai:embedding"]}));
        let mut alternate_model = sample_admin_provider_model(
            "model-openai-gpt5-b",
            "provider-openai",
            "global-gpt-5",
            "gpt-5-alt",
        );
        alternate_model.global_model_name = Some("text-embedding-3-small".to_string());
        alternate_model.global_model_display_name = Some("Text Embedding 3 Small".to_string());
        alternate_model.global_model_supported_capabilities = Some(json!(["embedding"]));
        alternate_model.global_model_config = Some(json!({"api_formats": ["openai:embedding"]}));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![global_model])
                .with_admin_provider_models(vec![primary_model, alternate_model]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!(
                "{gateway_url}/api/admin/providers/provider-openai/available-source-models"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["total"], 1);
        assert_eq!(
            payload["models"][0]["global_model_name"],
            "text-embedding-3-small"
        );
        assert_eq!(
            payload["models"][0]["capabilities"]["supports_embedding"],
            true
        );
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }
    #[tokio::test]
    async fn gateway_assigns_and_imports_admin_provider_models_locally_with_trusted_admin_principal(
    ) {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new()
            .route(
                "/api/admin/providers/provider-openai/assign-global-models",
                any({
                    let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                    move |_request: Request| {
                        let upstream_hits_inner = Arc::clone(&upstream_hits_inner);
                        async move {
                            *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                            (StatusCode::OK, Body::from("unexpected upstream hit"))
                        }
                    }
                }),
            )
            .route(
                "/api/admin/providers/provider-openai/import-from-upstream",
                any(move |_request: Request| {
                    let upstream_hits_inner = Arc::clone(&upstream_hits);
                    async move {
                        *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                        (StatusCode::OK, Body::from("unexpected upstream hit"))
                    }
                }),
            );

        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-openai", "openai", 10)],
            Vec::new(),
            Vec::new(),
        ));
        let global_model_repository = Arc::new(
            InMemoryGlobalModelReadRepository::seed(Vec::new())
                .with_admin_global_models(vec![
                    sample_admin_global_model("global-gpt-5", "gpt-5", "GPT 5"),
                    sample_admin_global_model("global-gpt-4.1", "gpt-4.1", "GPT 4.1"),
                ])
                .with_admin_provider_models(vec![sample_admin_provider_model(
                    "model-openai-gpt5",
                    "provider-openai",
                    "global-gpt-5",
                    "gpt-5-upstream",
                )]),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(
            admin_state().with_data_state_for_tests(
                GatewayDataState::with_provider_catalog_reader_for_tests(
                    provider_catalog_repository,
                )
                .with_global_model_repository_for_tests(global_model_repository.clone()),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let assign_response = reqwest::Client::new()
            .post(format!(
                "{gateway_url}/api/admin/providers/provider-openai/assign-global-models"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({"global_model_ids": ["global-gpt-5", "global-gpt-4.1"]}))
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(assign_response.status(), StatusCode::OK);
        let assign_payload: serde_json::Value = assign_response
            .json()
            .await
            .expect("json body should parse");
        assert_eq!(
            assign_payload["success"]
                .as_array()
                .expect("success array")
                .len(),
            1
        );
        assert_eq!(
            assign_payload["errors"]
                .as_array()
                .expect("errors array")
                .len(),
            1
        );

        let import_response = reqwest::Client::new()
            .post(format!(
                "{gateway_url}/api/admin/providers/provider-openai/import-from-upstream"
            ))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .json(&json!({
                "model_ids": ["gpt-5-upstream", "brand-new-model"],
                "price_per_request": 0.1
            }))
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(import_response.status(), StatusCode::OK);
        let import_payload: serde_json::Value = import_response
            .json()
            .await
            .expect("json body should parse");
        assert_eq!(
            import_payload["success"]
                .as_array()
                .expect("success array")
                .len(),
            2
        );
        assert_eq!(import_payload["success"][1]["created_global_model"], true);
        assert_eq!(*upstream_hits_clone.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }
}

mod external {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use aether_data_contracts::repository::proxy_nodes::StoredProxyNode;
    use aether_data_memory::proxy_nodes::InMemoryProxyNodeRepository;
    use axum::body::Body;
    use axum::routing::any;
    use axum::{extract::Request, Router};
    use base64::Engine as _;
    use http::StatusCode;
    use serde_json::json;

    use crate::control_misc_support::*;
    use aether_gateway_data::GatewayDataState;

    fn trusted_admin(request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        request
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
    }

    fn online_manual_proxy_node(node_id: &str, proxy_url: impl Into<String>) -> StoredProxyNode {
        let mut node = sample_proxy_node(node_id);
        node.name = node_id.to_string();
        node.status = "online".to_string();
        node.proxy_url = Some(proxy_url.into());
        node.last_used_at = None;
        node
    }

    #[tokio::test]
    async fn gateway_manages_admin_external_models_proxy_config_locally() {
        let manual_node = online_manual_proxy_node("manual-node", "http://127.0.0.1:8899");
        let mut offline_node = online_manual_proxy_node("offline-node", "http://127.0.0.1:8900");
        offline_node.status = "offline".to_string();
        let repository = Arc::new(InMemoryProxyNodeRepository::seed(vec![
            manual_node,
            offline_node,
        ]));
        let data_state = GatewayDataState::with_proxy_node_repository_for_tests(repository)
            .with_system_config_values_for_tests(Vec::<(String, serde_json::Value)>::new());
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(data_state));
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();
        let config_url = format!("{gateway_url}/api/admin/models/external/config");

        let response = trusted_admin(client.get(&config_url))
            .send()
            .await
            .expect("initial config request should succeed");
        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["proxy_node_id"], serde_json::Value::Null);

        for invalid_payload in [
            json!({}),
            json!({ "proxy_node_id": true }),
            json!({ "proxy_node_id": "" }),
            json!({ "proxy_node_id": "   " }),
        ] {
            let response = trusted_admin(client.put(&config_url))
                .json(&invalid_payload)
                .send()
                .await
                .expect("invalid config request should complete");
            assert_eq!(
                response.status(),
                StatusCode::BAD_REQUEST,
                "invalid payload should be rejected: {invalid_payload}"
            );
        }

        let response = trusted_admin(client.put(&config_url))
            .json(&json!({ "proxy_node_id": "missing-node" }))
            .send()
            .await
            .expect("missing-node config request should complete");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = trusted_admin(client.put(&config_url))
            .json(&json!({ "proxy_node_id": "offline-node" }))
            .send()
            .await
            .expect("offline-node config request should complete");
        assert_eq!(response.status(), StatusCode::CONFLICT);

        let response = trusted_admin(client.get(&config_url))
            .send()
            .await
            .expect("config should remain readable");
        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["proxy_node_id"], serde_json::Value::Null);

        let response = trusted_admin(client.put(&config_url))
            .json(&json!({ "proxy_node_id": "manual-node" }))
            .send()
            .await
            .expect("manual-node config request should succeed");
        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["proxy_node_id"], "manual-node");
        assert!(payload["cache_cleared"].is_boolean());

        let response = trusted_admin(client.get(&config_url))
            .send()
            .await
            .expect("saved config request should succeed");
        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["proxy_node_id"], "manual-node");

        let response = trusted_admin(client.put(&config_url))
            .json(&json!({ "proxy_node_id": null }))
            .send()
            .await
            .expect("direct config request should succeed");
        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["proxy_node_id"], serde_json::Value::Null);
        assert!(payload["cache_cleared"].is_boolean());

        gateway_handle.abort();
    }

    #[tokio::test]
    async fn gateway_serializes_external_models_proxy_selection_with_proxy_node_deletion() {
        let node_a = online_manual_proxy_node("node-a", "http://127.0.0.1:8898");
        let node_b = online_manual_proxy_node("node-b", "http://127.0.0.1:8899");
        let repository = Arc::new(InMemoryProxyNodeRepository::seed(vec![node_a, node_b]));
        let data_state = GatewayDataState::with_proxy_node_repository_for_tests(repository)
            .with_system_config_values_for_tests([(
                "external_models_proxy_node_id".to_string(),
                json!("node-a"),
            )]);
        let state = admin_state().with_data_state_for_tests(data_state.clone());
        let control_state = state.clone();
        let lock = control_state
            .runtime_state()
            .lock_try_acquire(
                ADMIN_EXTERNAL_MODELS_CONFIG_MUTATION_LOCK_KEY,
                "external-models-race-test",
                Duration::from_secs(60),
            )
            .await
            .expect("test mutation lock should be available")
            .expect("test mutation lock should be acquired");

        let gateway = build_router_with_state(state);
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();
        let config_url = format!("{gateway_url}/api/admin/models/external/config");

        let response = trusted_admin(client.put(&config_url))
            .json(&json!({ "proxy_node_id": "node-b" }))
            .send()
            .await
            .expect("contended config request should complete");
        assert_eq!(response.status(), StatusCode::CONFLICT);

        let response =
            trusted_admin(client.delete(format!("{gateway_url}/api/admin/proxy-nodes/node-a")))
                .send()
                .await
                .expect("contended delete request should complete");
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert_eq!(
            data_state
                .find_system_config_value("external_models_proxy_node_id")
                .await
                .expect("selector lookup should succeed"),
            Some(json!("node-a"))
        );
        assert!(data_state
            .find_proxy_node("node-a")
            .await
            .expect("node lookup should succeed")
            .is_some());

        assert!(control_state
            .runtime_state()
            .lock_release(&lock)
            .await
            .expect("test mutation lock should release"));

        let response = trusted_admin(client.put(&config_url))
            .json(&json!({ "proxy_node_id": "node-b" }))
            .send()
            .await
            .expect("config request should succeed after lock release");
        assert_eq!(response.status(), StatusCode::OK);

        let response =
            trusted_admin(client.delete(format!("{gateway_url}/api/admin/proxy-nodes/node-a")))
                .send()
                .await
                .expect("delete request should succeed after lock release");
        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["cleared_external_models_proxy"], false);
        assert_eq!(
            data_state
                .find_system_config_value("external_models_proxy_node_id")
                .await
                .expect("selector lookup should succeed"),
            Some(json!("node-b")),
            "deleting node A must not overwrite a concurrently chosen node B"
        );

        let response = trusted_admin(client.put(&config_url))
            .json(&json!({ "proxy_node_id": "node-a" }))
            .send()
            .await
            .expect("deleted-node config request should complete");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            data_state
                .find_system_config_value("external_models_proxy_node_id")
                .await
                .expect("selector lookup should succeed"),
            Some(json!("node-b")),
            "a failed save must not leave a dangling deleted node ID"
        );

        gateway_handle.abort();
    }

    #[tokio::test]
    async fn gateway_reports_unavailable_external_models_proxy_and_fails_closed() {
        let direct_source_hits = Arc::new(Mutex::new(0usize));
        let direct_source_hits_clone = Arc::clone(&direct_source_hits);
        let direct_source = Router::new().route(
            "/api.json",
            any(move |_request: Request| {
                let direct_source_hits_inner = Arc::clone(&direct_source_hits_clone);
                async move {
                    *direct_source_hits_inner.lock().expect("mutex should lock") += 1;
                    (
                        StatusCode::OK,
                        axum::Json(json!({
                            "unexpected-direct-provider": {
                                "name": "Unexpected direct fallback",
                                "models": {}
                            }
                        })),
                    )
                }
            }),
        );
        let (direct_source_url, direct_source_handle) = start_server(direct_source).await;
        let _guard =
            set_external_models_source_url_for_tests(&format!("{direct_source_url}/api.json"));

        let mut offline_node = online_manual_proxy_node("offline-node", "http://127.0.0.1:8900");
        offline_node.status = "offline".to_string();
        let repository = Arc::new(InMemoryProxyNodeRepository::seed(vec![offline_node]));
        let data_state = GatewayDataState::with_proxy_node_repository_for_tests(repository)
            .with_system_config_values_for_tests([(
                "external_models_proxy_node_id".to_string(),
                json!("offline-node"),
            )]);
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(data_state));
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();

        let response =
            trusted_admin(client.get(format!("{gateway_url}/api/admin/models/external/config")))
                .send()
                .await
                .expect("config request should succeed");
        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["proxy_node_id"], "offline-node");

        let response =
            trusted_admin(client.get(format!("{gateway_url}/api/admin/models/external")))
                .send()
                .await
                .expect("catalog request should complete");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(*direct_source_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        direct_source_handle.abort();
    }

    #[tokio::test]
    async fn gateway_rejects_external_models_proxy_config_when_data_stores_are_unavailable() {
        let gateway = build_router_with_state(admin_state_without_system_config_store());
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();

        let response =
            trusted_admin(client.put(format!("{gateway_url}/api/admin/models/external/config")))
                .json(&json!({ "proxy_node_id": null }))
                .send()
                .await
                .expect("missing config store request should complete");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        gateway_handle.abort();

        let data_state =
            GatewayDataState::disabled()
                .with_system_config_values_for_tests(Vec::<(String, serde_json::Value)>::new());
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(data_state));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response =
            trusted_admin(client.put(format!("{gateway_url}/api/admin/models/external/config")))
                .json(&json!({ "proxy_node_id": "manual-node" }))
                .send()
                .await
                .expect("missing proxy reader request should complete");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);

        gateway_handle.abort();
    }

    #[tokio::test]
    async fn gateway_handles_admin_external_models_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/external",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("unexpected upstream hit"))
                }
            }),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let external_source_hits = Arc::new(Mutex::new(0usize));
        let external_source_hits_clone = Arc::clone(&external_source_hits);
        let external_source = Router::new().route(
            "/api.json",
            any(move |_request: Request| {
                let external_source_hits_inner = Arc::clone(&external_source_hits_clone);
                async move {
                    *external_source_hits_inner
                        .lock()
                        .expect("mutex should lock") += 1;
                    (
                        StatusCode::OK,
                        axum::Json(json!({
                            "direct-provider": {
                                "name": "Direct",
                                "models": {
                                    "direct": {
                                        "name": "DIRECT"
                                    }
                                }
                            }
                        })),
                    )
                }
            }),
        );
        let (external_source_url, external_source_handle) = start_server(external_source).await;
        let proxy_hits = Arc::new(Mutex::new(0usize));
        let proxy_hits_clone = Arc::clone(&proxy_hits);
        let proxy_auths = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
        let proxy_auths_clone = Arc::clone(&proxy_auths);
        let proxy = Router::new().fallback(any(move |request: Request| {
            let proxy_hits_inner = Arc::clone(&proxy_hits_clone);
            let proxy_auths_inner = Arc::clone(&proxy_auths_clone);
            async move {
                *proxy_hits_inner.lock().expect("mutex should lock") += 1;
                proxy_auths_inner.lock().expect("mutex should lock").push(
                    request
                        .headers()
                        .get("proxy-authorization")
                        .and_then(|value| value.to_str().ok())
                        .map(str::to_string),
                );
                (
                    StatusCode::OK,
                    axum::Json(json!({
                        "manual-provider": {
                            "name": "Manual",
                            "models": {
                                "manual": {
                                    "name": "MANUAL"
                                }
                            }
                        }
                    })),
                )
            }
        }));
        let (proxy_url, proxy_handle) = start_server(proxy).await;
        let _guard =
            set_external_models_source_url_for_tests(&format!("{external_source_url}/api.json"));

        let mut manual_node = online_manual_proxy_node("manual-node", proxy_url);
        manual_node.proxy_username = Some("alice".to_string());
        let sealed_password = seal_proxy_node_password_for_testkit(&manual_node.id, "supersecret");
        manual_node.proxy_password = Some(sealed_password);
        let repository = Arc::new(InMemoryProxyNodeRepository::seed(vec![manual_node]));
        let data_state = GatewayDataState::with_proxy_node_repository_for_tests(repository)
            .with_system_config_values_for_tests(Vec::<(String, serde_json::Value)>::new());
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(data_state));
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();

        let response =
            trusted_admin(client.get(format!("{gateway_url}/api/admin/models/external")))
                .send()
                .await
                .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(
            payload["direct-provider"]["models"]["direct"]["name"],
            json!("DIRECT")
        );
        assert_eq!(*external_source_hits.lock().expect("mutex should lock"), 1);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        let response =
            trusted_admin(client.put(format!("{gateway_url}/api/admin/models/external/config")))
                .json(&json!({ "proxy_node_id": "manual-node" }))
                .send()
                .await
                .expect("proxy config request should succeed");
        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["proxy_node_id"], "manual-node");
        assert_eq!(payload["cache_cleared"], true);

        let response =
            trusted_admin(client.get(format!("{gateway_url}/api/admin/models/external")))
                .send()
                .await
                .expect("proxied request should succeed");
        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(
            payload["manual-provider"]["models"]["manual"]["name"],
            json!("MANUAL")
        );
        assert_eq!(*external_source_hits.lock().expect("mutex should lock"), 1);
        assert_eq!(*proxy_hits.lock().expect("mutex should lock"), 1);
        let expected_proxy_auth = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("alice:supersecret")
        );
        assert_eq!(
            proxy_auths.lock().expect("mutex should lock").as_slice(),
            [Some(expected_proxy_auth)]
        );

        gateway_handle.abort();
        proxy_handle.abort();
        external_source_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn gateway_clears_admin_external_models_cache_locally_with_trusted_admin_principal() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/api/admin/models/external/cache",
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

        let response = trusted_admin(
            reqwest::Client::new().delete(format!("{gateway_url}/api/admin/models/external/cache")),
        )
        .send()
        .await
        .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("json body should parse");
        assert_eq!(payload["cleared"], false);
        assert_eq!(payload["message"], "缓存不存在");
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }
}
