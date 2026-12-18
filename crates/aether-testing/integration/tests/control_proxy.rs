//! Migrated from the gateway crate's private `tests::control` scenarios.
//!
//! The gateway's own suite relied on `#[cfg(test)]` administrator identity and
//! private state helpers; these scenarios drive the real admin routes over HTTP
//! through a spawned gateway and seed the fixture administrator into the data
//! layer the production admin gate reads.

mod admin_path_encoding {
    use std::sync::{Arc, Mutex};

    use aether_integration_tests::support::control_misc_support::*;
    use axum::body::Body;
    use axum::routing::any;
    use axum::{extract::Request, Router};
    use http::StatusCode;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    #[tokio::test]
    async fn admin_encoded_path_authenticates_before_route_lookup() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/{*path}",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("proxied"))
                }
            }),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state());
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();

        let unauthenticated = client
            .get(format!("{gateway_url}/api/admin/users%2F123"))
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);
        // Unauthenticated responses must not leak gateway-internal metadata headers.
        assert!(unauthenticated
            .headers()
            .get("x-aether-execution-path")
            .is_none());
        assert!(unauthenticated
            .headers()
            .get("x-aether-control-route-class")
            .is_none());
        let payload: serde_json::Value = unauthenticated
            .json()
            .await
            .expect("json body should parse");
        assert_eq!(payload["detail"], "admin authentication required");
        assert!(payload.get("route_family").is_none());
        assert!(payload.get("route_kind").is_none());

        let encoded_prefix_unauthenticated = client
            .get(format!("{gateway_url}/api/admin%2Fusers"))
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(
            encoded_prefix_unauthenticated.status(),
            StatusCode::UNAUTHORIZED
        );

        let authenticated = client
            .get(format!("{gateway_url}/api/admin/users%2F123"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(authenticated.status(), StatusCode::NOT_FOUND);
        let payload: serde_json::Value =
            authenticated.json().await.expect("json body should parse");
        assert_eq!(payload["detail"], "admin route not found");
        assert!(payload.get("route_family").is_none());
        assert!(payload.get("route_kind").is_none());

        let encoded_prefix_authenticated = client
            .get(format!("{gateway_url}/api/admin%2Fusers"))
            .bearer_auth(test_admin_access_token())
            .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(encoded_prefix_authenticated.status(), StatusCode::NOT_FOUND);
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn admin_namespace_variants_never_reach_an_admin_handler_or_upstream() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/{*path}",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (StatusCode::OK, Body::from("proxied"))
                }
            }),
        );

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state());
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        // The admin gate matches the decoded path by exact prefix, so `.` segments
        // and repeated slashes fall through to the local route-not-found response
        // instead of being forwarded anywhere. A double-encoded traversal still
        // matches the admin prefix after one decode, so it stops at the gate.
        for (path, expected) in [
            ("/api/./admin/users", StatusCode::NOT_FOUND),
            ("//api/admin/users", StatusCode::NOT_FOUND),
            ("/api/admin/%252e%252e/users", StatusCode::UNAUTHORIZED),
        ] {
            let status = raw_request_status(&gateway_url, path).await;
            assert_eq!(status, expected.as_u16(), "path {path}");
        }
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }

    #[tokio::test]
    async fn admin_path_rejects_traversal_backslash_and_malformed_encoding() {
        let gateway = build_router_with_state(admin_state());
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        for path in [
            "/api/admin/%2e%2e/users",
            "/api/admin/%5cusers",
            "/api/admin/%zz",
            "/api/admin/%2",
        ] {
            let status = raw_request_status(&gateway_url, path).await;
            assert_eq!(status, StatusCode::BAD_REQUEST.as_u16(), "path {path}");
        }

        gateway_handle.abort();
    }

    async fn raw_request_status(gateway_url: &str, path: &str) -> u16 {
        let authority = gateway_url
            .strip_prefix("http://")
            .expect("gateway url should use http");
        let mut stream = TcpStream::connect(authority)
            .await
            .expect("raw request should connect");
        let request =
            format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .await
            .expect("raw request should write");
        let mut response = Vec::new();
        stream
            .read_to_end(&mut response)
            .await
            .expect("raw response should read");
        let response = String::from_utf8_lossy(&response);
        response
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|status| status.parse().ok())
            .expect("raw response should contain a status code")
    }

    #[tokio::test]
    async fn admin_encoded_path_rate_limits_authentication_attempts() {
        let gateway = build_router_with_state(admin_state());
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();

        for _ in 0..30 {
            let response = client
                .get(format!("{gateway_url}/api/admin/users%2F123"))
                .bearer_auth("not-a-valid-token")
                .send()
                .await
                .expect("request should succeed");
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }

        let limited = client
            .get(format!("{gateway_url}/api/admin/users%2F123"))
            .bearer_auth("not-a-valid-token")
            .send()
            .await
            .expect("request should succeed");
        assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(limited.headers().get(http::header::RETRY_AFTER).is_some());

        gateway_handle.abort();
    }
}

mod embeddings {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use aether_contracts::{ExecutionPlan, ExecutionResult, ResponseBody};
    use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
    use base64::Engine as _;
    use http::StatusCode;
    use serde_json::json;

    use aether_contracts::headers::CONTROL_ENDPOINT_SIGNATURE_HEADER;
    use aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow;
    use aether_gateway_data::GatewayDataState;
    use aether_integration_tests::support::control_misc_support::*;

    fn embedding_success_state() -> AppState {
        let mut snapshot = sample_currently_usable_auth_snapshot(
            "key-embedding-success",
            "user-embedding-success",
        );
        snapshot.user_allowed_providers = None;
        snapshot.api_key_allowed_providers = None;
        snapshot.user_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.api_key_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.user_allowed_models = Some(vec!["text-embedding-3-small".to_string()]);
        snapshot.api_key_allowed_models = Some(vec!["text-embedding-3-small".to_string()]);
        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-embedding-success")),
            snapshot,
        )]));
        let candidate_repository =
            Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
                embedding_candidate_row(),
            ]));
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider(
                "provider-embedding",
                "OpenAI Embeddings",
                1,
            )],
            vec![sample_endpoint(
                "endpoint-embedding",
                "provider-embedding",
                "openai:embedding",
                "https://api.openai.example",
            )],
            vec![sample_bound_key(
                "key-upstream-embedding",
                "provider-embedding",
                "openai:embedding",
                "sk-upstream-embedding",
            )],
        ));
        let data_state =
            GatewayDataState::with_provider_catalog_and_minimal_candidate_selection_for_tests(
                provider_catalog_repository,
                candidate_repository,
            )
            .with_auth_api_key_reader(auth_repository)
            .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY);

        admin_state().with_data_state_for_tests(data_state)
    }

    fn embedding_scripted_sync_execution(
    ) -> impl Fn(&ExecutionPlan) -> Result<ExecutionResult, String> + Send + Sync + 'static {
        |plan| {
            assert_embedding_execution_plan(plan);
            Ok(embedding_execution_result(plan))
        }
    }

    fn gemini_embedding_success_state(client_api_format: &str) -> AppState {
        let mut snapshot = sample_currently_usable_auth_snapshot(
            "key-gemini-embedding-success",
            "user-gemini-embedding-success",
        );
        snapshot.user_allowed_providers = None;
        snapshot.api_key_allowed_providers = None;
        snapshot.user_allowed_api_formats = Some(vec![client_api_format.to_string()]);
        snapshot.api_key_allowed_api_formats = Some(vec![client_api_format.to_string()]);
        snapshot.user_allowed_models = Some(vec!["gemini-embedding-2-preview".to_string()]);
        snapshot.api_key_allowed_models = Some(vec!["gemini-embedding-2-preview".to_string()]);
        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-gemini-embedding-success")),
            snapshot,
        )]));
        let candidate_repository =
            Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
                gemini_embedding_candidate_row(),
            ]));
        let mut provider = sample_provider("provider-gemini-embedding", "Gemini Embeddings", 1);
        provider.provider_type = "gemini".to_string();
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![provider],
            vec![sample_endpoint(
                "endpoint-gemini-embedding",
                "provider-gemini-embedding",
                "gemini:embedding",
                "https://generativelanguage.googleapis.com/v1beta",
            )],
            vec![sample_bound_key(
                "key-upstream-gemini-embedding",
                "provider-gemini-embedding",
                "gemini:embedding",
                "sk-upstream-gemini-embedding",
            )],
        ));
        let data_state =
            GatewayDataState::with_provider_catalog_and_minimal_candidate_selection_for_tests(
                provider_catalog_repository,
                candidate_repository,
            )
            .with_auth_api_key_reader(auth_repository)
            .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY);

        admin_state().with_data_state_for_tests(data_state)
    }

    fn vertex_gemini_embedding_success_state() -> AppState {
        let mut snapshot = sample_currently_usable_auth_snapshot(
            "key-vertex-gemini-embedding-success",
            "user-vertex-gemini-embedding-success",
        );
        snapshot.user_allowed_providers = None;
        snapshot.api_key_allowed_providers =
            Some(vec!["openai".to_string(), "vertex_ai".to_string()]);
        snapshot.user_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.api_key_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.user_allowed_models = Some(vec!["gemini-embedding-2-preview".to_string()]);
        snapshot.api_key_allowed_models = Some(vec!["gemini-embedding-2-preview".to_string()]);
        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-vertex-gemini-embedding-success")),
            snapshot,
        )]));
        let candidate_repository =
            Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
                vertex_gemini_embedding_candidate_row(),
            ]));
        let mut provider = sample_provider("provider-vertex-gemini-embedding", "Vertex AI", 1);
        provider.provider_type = "vertex_ai".to_string();
        let mut key = sample_bound_key(
            "key-upstream-vertex-gemini-embedding",
            "provider-vertex-gemini-embedding",
            "gemini:embedding",
            "sk-upstream-vertex-gemini-embedding",
        );
        key.allowed_models = Some(json!(["gemini-embedding-2"]));
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![provider],
            vec![sample_endpoint(
                "endpoint-vertex-gemini-embedding",
                "provider-vertex-gemini-embedding",
                "gemini:embedding",
                "https://aiplatform.googleapis.com",
            )],
            vec![key],
        ));
        let data_state =
            GatewayDataState::with_provider_catalog_and_minimal_candidate_selection_for_tests(
                provider_catalog_repository,
                candidate_repository,
            )
            .with_auth_api_key_reader(auth_repository)
            .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY);

        admin_state().with_data_state_for_tests(data_state)
    }

    fn aliyun_embedding_success_state() -> AppState {
        let mut snapshot = sample_currently_usable_auth_snapshot(
            "key-aliyun-embedding-success",
            "user-aliyun-embedding-success",
        );
        snapshot.user_allowed_providers = None;
        snapshot.api_key_allowed_providers = None;
        snapshot.user_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.api_key_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.user_allowed_models = Some(vec!["qwen3-vl-embedding".to_string()]);
        snapshot.api_key_allowed_models = Some(vec!["qwen3-vl-embedding".to_string()]);
        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-aliyun-embedding-success")),
            snapshot,
        )]));
        let candidate_repository =
            Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
                aliyun_embedding_candidate_row(),
            ]));
        let mut provider = sample_provider("provider-aliyun-embedding", "Aliyun DashScope", 1);
        provider.provider_type = "aliyun".to_string();
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![provider],
            vec![sample_endpoint(
                "endpoint-aliyun-embedding",
                "provider-aliyun-embedding",
                "aliyun:multimodal_embedding",
                "https://dashscope.aliyuncs.com",
            )],
            vec![sample_bound_key(
                "key-upstream-aliyun-embedding",
                "provider-aliyun-embedding",
                "aliyun:multimodal_embedding",
                "sk-upstream-aliyun-embedding",
            )],
        ));
        let data_state =
            GatewayDataState::with_provider_catalog_and_minimal_candidate_selection_for_tests(
                provider_catalog_repository,
                candidate_repository,
            )
            .with_auth_api_key_reader(auth_repository)
            .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY);

        admin_state().with_data_state_for_tests(data_state)
    }

    fn mixed_embedding_success_state() -> AppState {
        let mut snapshot = sample_currently_usable_auth_snapshot(
            "key-mixed-embedding-success",
            "user-mixed-embedding-success",
        );
        snapshot.user_allowed_providers = None;
        snapshot.api_key_allowed_providers = None;
        snapshot.user_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.api_key_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.user_allowed_models = Some(vec!["qwen3-vl-embedding".to_string()]);
        snapshot.api_key_allowed_models = Some(vec!["qwen3-vl-embedding".to_string()]);
        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-mixed-embedding-success")),
            snapshot,
        )]));

        let mut openai_candidate = embedding_candidate_row();
        openai_candidate.model_id = "model-openai-qwen-vl-embedding".to_string();
        openai_candidate.global_model_id = "global-qwen3-vl-embedding".to_string();
        openai_candidate.global_model_name = "qwen3-vl-embedding".to_string();
        openai_candidate.model_provider_model_name = "openai-qwen-fallback".to_string();
        let candidate_repository =
            Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
                openai_candidate,
                aliyun_embedding_candidate_row(),
            ]));

        let mut aliyun_provider =
            sample_provider("provider-aliyun-embedding", "Aliyun DashScope", 1);
        aliyun_provider.provider_type = "aliyun".to_string();
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![
                sample_provider("provider-embedding", "OpenAI Embeddings", 1),
                aliyun_provider,
            ],
            vec![
                sample_endpoint(
                    "endpoint-embedding",
                    "provider-embedding",
                    "openai:embedding",
                    "https://api.openai.example",
                ),
                sample_endpoint(
                    "endpoint-aliyun-embedding",
                    "provider-aliyun-embedding",
                    "aliyun:multimodal_embedding",
                    "https://dashscope.aliyuncs.com",
                ),
            ],
            vec![
                sample_bound_key(
                    "key-upstream-embedding",
                    "provider-embedding",
                    "openai:embedding",
                    "sk-upstream-embedding",
                ),
                sample_bound_key(
                    "key-upstream-aliyun-embedding",
                    "provider-aliyun-embedding",
                    "aliyun:multimodal_embedding",
                    "sk-upstream-aliyun-embedding",
                ),
            ],
        ));
        let data_state =
            GatewayDataState::with_provider_catalog_and_minimal_candidate_selection_for_tests(
                provider_catalog_repository,
                candidate_repository,
            )
            .with_auth_api_key_reader(auth_repository)
            .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY);

        admin_state().with_data_state_for_tests(data_state)
    }

    fn gemini_embedding_conversion_scripted_sync_execution(
    ) -> impl Fn(&ExecutionPlan) -> Result<ExecutionResult, String> + Send + Sync + 'static {
        |plan| {
            assert_openai_to_gemini_embedding_execution_plan(plan);
            Ok(gemini_embedding_execution_result(plan))
        }
    }

    fn aliyun_embedding_conversion_scripted_sync_execution(
        expected_contents: serde_json::Value,
        expected_parameters: Option<serde_json::Value>,
    ) -> impl Fn(&ExecutionPlan) -> Result<ExecutionResult, String> + Send + Sync + 'static {
        let expected_contents = Arc::new(expected_contents);
        let expected_parameters = Arc::new(expected_parameters);
        move |plan| {
            assert_openai_to_aliyun_embedding_execution_plan(
                plan,
                &expected_contents,
                expected_parameters.as_ref().as_ref(),
            );
            Ok(aliyun_embedding_execution_result(plan))
        }
    }

    fn vertex_gemini_embedding_conversion_scripted_sync_execution(
    ) -> impl Fn(&ExecutionPlan) -> Result<ExecutionResult, String> + Send + Sync + 'static {
        |plan| {
            assert_openai_to_vertex_gemini_embedding_execution_plan(plan);
            Ok(vertex_gemini_embedding_execution_result(plan))
        }
    }

    fn gemini_embedding_batch_conversion_scripted_sync_execution(
    ) -> impl Fn(&ExecutionPlan) -> Result<ExecutionResult, String> + Send + Sync + 'static {
        |plan| {
            assert_openai_to_gemini_batch_embedding_execution_plan(plan);
            Ok(gemini_batch_embedding_execution_result(plan))
        }
    }

    fn gemini_embedding_native_scripted_sync_execution(
    ) -> impl Fn(&ExecutionPlan) -> Result<ExecutionResult, String> + Send + Sync + 'static {
        |plan| {
            assert_native_gemini_embedding_execution_plan(plan);
            Ok(gemini_embedding_execution_result(plan))
        }
    }

    fn embedding_candidate_row() -> StoredMinimalCandidateSelectionRow {
        StoredMinimalCandidateSelectionRow {
            provider_id: "provider-embedding".to_string(),
            provider_name: "OpenAI Embeddings".to_string(),
            provider_type: "custom".to_string(),
            provider_priority: 1,
            provider_is_active: true,
            endpoint_id: "endpoint-embedding".to_string(),
            endpoint_api_format: "openai:embedding".to_string(),
            endpoint_api_family: Some("openai".to_string()),
            endpoint_kind: Some("embedding".to_string()),
            endpoint_is_active: true,
            key_id: "key-upstream-embedding".to_string(),
            key_name: "default".to_string(),
            key_auth_type: "api_key".to_string(),
            key_is_active: true,
            key_api_formats: Some(vec!["openai:embedding".to_string()]),
            key_allowed_models: None,
            key_capabilities: None,
            key_internal_priority: 50,
            key_global_priority_by_format: None,
            model_id: "model-embedding-small".to_string(),
            global_model_id: "global-embedding-small".to_string(),
            global_model_name: "text-embedding-3-small".to_string(),
            global_model_mappings: None,
            global_model_supports_streaming: Some(false),
            model_provider_model_name: "upstream-embedding".to_string(),
            model_provider_model_mappings: None,
            model_supports_streaming: Some(false),
            model_is_active: true,
            model_is_available: true,
        }
    }

    fn gemini_embedding_candidate_row() -> StoredMinimalCandidateSelectionRow {
        StoredMinimalCandidateSelectionRow {
            provider_id: "provider-gemini-embedding".to_string(),
            provider_name: "Gemini Embeddings".to_string(),
            provider_type: "gemini".to_string(),
            provider_priority: 1,
            provider_is_active: true,
            endpoint_id: "endpoint-gemini-embedding".to_string(),
            endpoint_api_format: "gemini:embedding".to_string(),
            endpoint_api_family: Some("gemini".to_string()),
            endpoint_kind: Some("embedding".to_string()),
            endpoint_is_active: true,
            key_id: "key-upstream-gemini-embedding".to_string(),
            key_name: "default".to_string(),
            key_auth_type: "api_key".to_string(),
            key_is_active: true,
            key_api_formats: Some(vec!["gemini:embedding".to_string()]),
            key_allowed_models: None,
            key_capabilities: None,
            key_internal_priority: 50,
            key_global_priority_by_format: None,
            model_id: "model-gemini-embedding-preview".to_string(),
            global_model_id: "global-gemini-embedding-preview".to_string(),
            global_model_name: "gemini-embedding-2-preview".to_string(),
            global_model_mappings: None,
            global_model_supports_streaming: Some(false),
            model_provider_model_name: "gemini-embedding-2-preview".to_string(),
            model_provider_model_mappings: None,
            model_supports_streaming: Some(false),
            model_is_active: true,
            model_is_available: true,
        }
    }

    fn vertex_gemini_embedding_candidate_row() -> StoredMinimalCandidateSelectionRow {
        let mut row = gemini_embedding_candidate_row();
        row.provider_id = "provider-vertex-gemini-embedding".to_string();
        row.provider_name = "Vertex AI".to_string();
        row.provider_type = "vertex_ai".to_string();
        row.endpoint_id = "endpoint-vertex-gemini-embedding".to_string();
        row.key_id = "key-upstream-vertex-gemini-embedding".to_string();
        row.key_name = "default".to_string();
        row.key_allowed_models = Some(vec!["gemini-embedding-2".to_string()]);
        row.model_provider_model_name = "gemini-embedding-2".to_string();
        row
    }

    fn aliyun_embedding_candidate_row() -> StoredMinimalCandidateSelectionRow {
        StoredMinimalCandidateSelectionRow {
            provider_id: "provider-aliyun-embedding".to_string(),
            provider_name: "Aliyun DashScope".to_string(),
            provider_type: "aliyun".to_string(),
            provider_priority: 1,
            provider_is_active: true,
            endpoint_id: "endpoint-aliyun-embedding".to_string(),
            endpoint_api_format: "aliyun:multimodal_embedding".to_string(),
            endpoint_api_family: Some("aliyun".to_string()),
            endpoint_kind: Some("multimodal_embedding".to_string()),
            endpoint_is_active: true,
            key_id: "key-upstream-aliyun-embedding".to_string(),
            key_name: "default".to_string(),
            key_auth_type: "api_key".to_string(),
            key_is_active: true,
            key_api_formats: Some(vec!["aliyun:multimodal_embedding".to_string()]),
            key_allowed_models: None,
            key_capabilities: None,
            key_internal_priority: 50,
            key_global_priority_by_format: None,
            model_id: "model-qwen3-vl-embedding".to_string(),
            global_model_id: "global-qwen3-vl-embedding".to_string(),
            global_model_name: "qwen3-vl-embedding".to_string(),
            global_model_mappings: None,
            global_model_supports_streaming: Some(false),
            model_provider_model_name: "qwen3-vl-embedding".to_string(),
            model_provider_model_mappings: None,
            model_supports_streaming: Some(false),
            model_is_active: true,
            model_is_available: true,
        }
    }

    fn assert_embedding_execution_plan(plan: &ExecutionPlan) {
        assert_eq!(plan.client_api_format, "openai:embedding");
        assert_eq!(plan.provider_api_format, "openai:embedding");
        assert_eq!(plan.method, "POST");
        assert_eq!(plan.url, "https://api.openai.example/embeddings");
        assert_eq!(plan.model_name.as_deref(), Some("text-embedding-3-small"));
        let body = plan.body.json_body.as_ref().expect("json request body");
        assert_eq!(body["model"], "upstream-embedding");
        assert!(body.get("input").is_some());
    }

    fn assert_openai_to_aliyun_embedding_execution_plan(
        plan: &ExecutionPlan,
        expected_contents: &serde_json::Value,
        expected_parameters: Option<&serde_json::Value>,
    ) {
        assert_eq!(plan.client_api_format, "openai:embedding");
        assert_eq!(plan.provider_api_format, "aliyun:multimodal_embedding");
        assert_eq!(plan.method, "POST");
        assert_eq!(
        plan.url,
        "https://dashscope.aliyuncs.com/api/v1/services/embeddings/multimodal-embedding/multimodal-embedding"
    );
        assert_eq!(
            plan.headers.get("authorization").map(String::as_str),
            Some("Bearer sk-upstream-aliyun-embedding")
        );
        assert_eq!(plan.model_name.as_deref(), Some("qwen3-vl-embedding"));
        assert!(!plan.stream);
        let body = plan.body.json_body.as_ref().expect("json request body");
        assert_eq!(body["model"], "qwen3-vl-embedding");
        assert_eq!(&body["input"]["contents"], expected_contents);
        match expected_parameters {
            Some(expected) => assert_eq!(&body["parameters"], expected),
            None => assert!(body.get("parameters").is_none()),
        }
        assert!(body.get("messages").is_none());
    }

    fn assert_openai_to_gemini_embedding_execution_plan(plan: &ExecutionPlan) {
        assert_eq!(plan.client_api_format, "openai:embedding");
        assert_eq!(plan.provider_api_format, "gemini:embedding");
        assert_eq!(plan.method, "POST");
        assert_eq!(
        plan.url,
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-embedding-2-preview:embedContent"
    );
        assert_eq!(
            plan.headers.get("x-goog-api-key").map(String::as_str),
            Some("sk-upstream-gemini-embedding")
        );
        assert_eq!(
            plan.model_name.as_deref(),
            Some("gemini-embedding-2-preview")
        );
        assert!(!plan.stream);
        let body = plan.body.json_body.as_ref().expect("json request body");
        assert_eq!(body["model"], "gemini-embedding-2-preview");
        assert_eq!(body["content"]["parts"][0]["text"], "hello");
        assert!(body.get("input").is_none());
        assert!(body.get("messages").is_none());
    }

    fn assert_openai_to_vertex_gemini_embedding_execution_plan(plan: &ExecutionPlan) {
        assert_eq!(plan.provider_id, "provider-vertex-gemini-embedding");
        assert_eq!(plan.client_api_format, "openai:embedding");
        assert_eq!(plan.provider_api_format, "gemini:embedding");
        assert_eq!(plan.method, "POST");
        assert_eq!(
        plan.url,
        "https://aiplatform.googleapis.com/v1/publishers/google/models/gemini-embedding-2:predict?key=sk-upstream-vertex-gemini-embedding"
    );
        assert_eq!(
            plan.model_name.as_deref(),
            Some("gemini-embedding-2-preview")
        );
        assert!(!plan.stream);
        let body = plan.body.json_body.as_ref().expect("json request body");
        assert!(
            body.get("model").is_none(),
            "Vertex predict carries the model in the path; the body must not repeat it"
        );
        assert_eq!(body["instances"][0]["content"], "hello");
        assert!(body.get("content").is_none());
        assert!(body.get("input").is_none());
        assert!(body.get("messages").is_none());
    }

    fn assert_openai_to_gemini_batch_embedding_execution_plan(plan: &ExecutionPlan) {
        assert_eq!(plan.client_api_format, "openai:embedding");
        assert_eq!(plan.provider_api_format, "gemini:embedding");
        assert_eq!(plan.method, "POST");
        assert_eq!(
        plan.url,
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-embedding-2-preview:batchEmbedContents"
    );
        assert_eq!(
            plan.headers.get("x-goog-api-key").map(String::as_str),
            Some("sk-upstream-gemini-embedding")
        );
        assert!(!plan.stream);
        let body = plan.body.json_body.as_ref().expect("json request body");
        assert!(body.get("model").is_none());
        let requests = body["requests"].as_array().expect("batch requests");
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0]["model"], "models/gemini-embedding-2-preview");
        assert_eq!(requests[0]["content"]["parts"][0]["text"], "hello");
        assert_eq!(requests[1]["model"], "models/gemini-embedding-2-preview");
        assert_eq!(requests[1]["content"]["parts"][0]["text"], "world");
        assert!(body.get("input").is_none());
        assert!(body.get("messages").is_none());
    }

    fn assert_native_gemini_embedding_execution_plan(plan: &ExecutionPlan) {
        assert_eq!(plan.client_api_format, "gemini:embedding");
        assert_eq!(plan.provider_api_format, "gemini:embedding");
        assert_eq!(plan.method, "POST");
        assert_eq!(
        plan.url,
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-embedding-2-preview:embedContent"
    );
        assert_eq!(
            plan.headers.get("x-goog-api-key").map(String::as_str),
            Some("sk-upstream-gemini-embedding")
        );
        assert_eq!(
            plan.model_name.as_deref(),
            Some("gemini-embedding-2-preview")
        );
        assert!(!plan.stream);
        assert!(plan.body.json_body.is_none());
        let body_bytes = base64::engine::general_purpose::STANDARD
            .decode(
                plan.body
                    .body_bytes_b64
                    .as_deref()
                    .expect("original request body bytes"),
            )
            .expect("request body should decode");
        let body: serde_json::Value =
            serde_json::from_slice(&body_bytes).expect("request body should parse");
        assert_eq!(body["content"]["parts"][0]["text"], "hello");
        assert!(body.get("input").is_none());
        assert!(body.get("messages").is_none());
    }

    fn embedding_execution_result(plan: &ExecutionPlan) -> ExecutionResult {
        ExecutionResult {
            request_id: plan.request_id.clone(),
            candidate_id: plan.candidate_id.clone(),
            status_code: 200,
            headers: BTreeMap::from([("content-type".to_string(), "application/json".to_string())]),
            response_observation: None,
            body: Some(ResponseBody {
                json_body: Some(json!({
                    "object": "list",
                    "model": "upstream-embedding",
                    "data": [
                        {"object": "embedding", "index": 0, "embedding": [0.1, 0.2, 0.3]}
                    ],
                    "usage": {"prompt_tokens": 4, "total_tokens": 4}
                })),
                body_bytes_b64: None,
            }),
            telemetry: None,
            error: None,
        }
    }

    fn gemini_embedding_execution_result(plan: &ExecutionPlan) -> ExecutionResult {
        ExecutionResult {
            request_id: plan.request_id.clone(),
            candidate_id: plan.candidate_id.clone(),
            status_code: 200,
            headers: BTreeMap::from([("content-type".to_string(), "application/json".to_string())]),
            response_observation: None,
            body: Some(ResponseBody {
                json_body: Some(json!({
                    "model": "gemini-embedding-2-preview",
                    "embedding": {
                        "values": [0.1, 0.2, 0.3]
                    },
                    "usageMetadata": {
                        "promptTokenCount": 4,
                        "totalTokenCount": 4
                    }
                })),
                body_bytes_b64: None,
            }),
            telemetry: None,
            error: None,
        }
    }

    fn vertex_gemini_embedding_execution_result(plan: &ExecutionPlan) -> ExecutionResult {
        ExecutionResult {
            request_id: plan.request_id.clone(),
            candidate_id: plan.candidate_id.clone(),
            status_code: 200,
            headers: BTreeMap::from([("content-type".to_string(), "application/json".to_string())]),
            response_observation: None,
            body: Some(ResponseBody {
                json_body: Some(json!({
                    "predictions": [
                        {
                            "embeddings": {
                                "values": [0.1, 0.2, 0.3]
                            }
                        }
                    ],
                    "deployedModelId": "gemini-embedding-2"
                })),
                body_bytes_b64: None,
            }),
            telemetry: None,
            error: None,
        }
    }

    fn gemini_batch_embedding_execution_result(plan: &ExecutionPlan) -> ExecutionResult {
        ExecutionResult {
            request_id: plan.request_id.clone(),
            candidate_id: plan.candidate_id.clone(),
            status_code: 200,
            headers: BTreeMap::from([("content-type".to_string(), "application/json".to_string())]),
            response_observation: None,
            body: Some(ResponseBody {
                json_body: Some(json!({
                    "model": "gemini-embedding-2-preview",
                    "embeddings": [
                        {"values": [0.1, 0.2, 0.3]},
                        {"values": [0.4, 0.5, 0.6]}
                    ],
                    "usageMetadata": {
                        "promptTokenCount": 8,
                        "totalTokenCount": 8
                    }
                })),
                body_bytes_b64: None,
            }),
            telemetry: None,
            error: None,
        }
    }

    fn aliyun_embedding_execution_result(plan: &ExecutionPlan) -> ExecutionResult {
        ExecutionResult {
            request_id: plan.request_id.clone(),
            candidate_id: plan.candidate_id.clone(),
            status_code: 200,
            headers: BTreeMap::from([("content-type".to_string(), "application/json".to_string())]),
            response_observation: None,
            body: Some(ResponseBody {
                json_body: Some(json!({
                    "output": {
                        "embeddings": [
                            {
                                "index": 0,
                                "embedding": [0.1, 0.2, 0.3],
                                "type": "fusion"
                            }
                        ]
                    },
                    "usage": {
                        "input_tokens": 432,
                        "input_tokens_details": {
                            "image_tokens": 402,
                            "text_tokens": 30
                        },
                        "output_tokens": 1,
                        "total_tokens": 433
                    },
                    "request_id": "aliyun-request-1"
                })),
                body_bytes_b64: None,
            }),
            telemetry: None,
            error: None,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_accepts_openai_payload() {
        embeddings_route_accepts_openai_payload_impl().await;
    }

    async fn embeddings_route_accepts_openai_payload_impl() {
        let gateway = build_router_with_state(
            embedding_success_state().with_execution_runtime_sync_override_for_testkit(
                embedding_scripted_sync_execution(),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(http::header::AUTHORIZATION, "Bearer sk-embedding-success")
            .json(&json!({
                "model": "text-embedding-3-small",
                "input": ["hello", "world"]
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(CONTROL_ENDPOINT_SIGNATURE_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("openai:embedding")
        );
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(payload["object"], "list");
        assert_eq!(payload["data"][0]["object"], "embedding");
        assert_eq!(payload["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_converts_openai_payload_to_gemini_embedding_provider() {
        embeddings_route_converts_openai_payload_to_gemini_embedding_provider_impl().await;
    }

    async fn embeddings_route_converts_openai_payload_to_gemini_embedding_provider_impl() {
        let gateway = build_router_with_state(
            gemini_embedding_success_state("openai:embedding")
                .with_execution_runtime_sync_override_for_testkit(
                    gemini_embedding_conversion_scripted_sync_execution(),
                ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-gemini-embedding-success",
            )
            .json(&json!({
                "model": "gemini-embedding-2-preview",
                "input": "hello"
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(CONTROL_ENDPOINT_SIGNATURE_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("openai:embedding")
        );
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(payload["object"], "list");
        assert_eq!(payload["model"], "gemini-embedding-2-preview");
        assert_eq!(payload["data"][0]["object"], "embedding");
        assert_eq!(payload["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));
        assert_eq!(payload["usage"]["prompt_tokens"], json!(4));
        assert_eq!(payload["usage"]["total_tokens"], json!(4));

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_converts_openai_payload_to_vertex_gemini_embedding_provider() {
        embeddings_route_converts_openai_payload_to_vertex_gemini_embedding_provider_impl().await;
    }

    async fn embeddings_route_converts_openai_payload_to_vertex_gemini_embedding_provider_impl() {
        let gateway = build_router_with_state(
            vertex_gemini_embedding_success_state()
                .with_execution_runtime_sync_override_for_testkit(
                    vertex_gemini_embedding_conversion_scripted_sync_execution(),
                ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-vertex-gemini-embedding-success",
            )
            .json(&json!({
                "model": "gemini-embedding-2-preview",
                "input": "hello"
            }))
            .send()
            .await
            .expect("request should succeed");

        let endpoint_signature = response
            .headers()
            .get(CONTROL_ENDPOINT_SIGNATURE_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let status = response.status();
        let body_text = response.text().await.expect("body should read");
        assert_eq!(
            status,
            StatusCode::OK,
            "unexpected response body: {body_text}"
        );
        assert_eq!(endpoint_signature.as_deref(), Some("openai:embedding"));
        let payload: serde_json::Value =
            serde_json::from_str(&body_text).expect("body should parse");
        assert_eq!(payload["object"], "list");
        assert_eq!(payload["model"], "gemini-embedding-2");
        assert_eq!(payload["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_converts_openai_batch_payload_to_gemini_batch_endpoint() {
        embeddings_route_converts_openai_batch_payload_to_gemini_batch_endpoint_impl().await;
    }

    async fn embeddings_route_converts_openai_batch_payload_to_gemini_batch_endpoint_impl() {
        let gateway = build_router_with_state(
            gemini_embedding_success_state("openai:embedding")
                .with_execution_runtime_sync_override_for_testkit(
                    gemini_embedding_batch_conversion_scripted_sync_execution(),
                ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-gemini-embedding-success",
            )
            .json(&json!({
                "model": "gemini-embedding-2-preview",
                "input": ["hello", "world"]
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(CONTROL_ENDPOINT_SIGNATURE_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("openai:embedding")
        );
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(payload["object"], "list");
        assert_eq!(payload["data"].as_array().map(Vec::len), Some(2));
        assert_eq!(payload["data"][0]["index"], json!(0));
        assert_eq!(payload["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));
        assert_eq!(payload["data"][1]["index"], json!(1));
        assert_eq!(payload["data"][1]["embedding"], json!([0.4, 0.5, 0.6]));
        assert_eq!(payload["usage"]["prompt_tokens"], json!(8));
        assert_eq!(payload["usage"]["total_tokens"], json!(8));

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_converts_text_payload_to_aliyun_embedding_provider() {
        embeddings_route_converts_text_payload_to_aliyun_embedding_provider_impl().await;
    }

    async fn embeddings_route_converts_text_payload_to_aliyun_embedding_provider_impl() {
        let gateway = build_router_with_state(
            aliyun_embedding_success_state().with_execution_runtime_sync_override_for_testkit(
                aliyun_embedding_conversion_scripted_sync_execution(
                    json!([{ "text": "hello" }]),
                    Some(json!({ "dimension": 1024 })),
                ),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-aliyun-embedding-success",
            )
            .json(&json!({
                "model": "qwen3-vl-embedding",
                "input": "hello",
                "dimensions": 1024
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(CONTROL_ENDPOINT_SIGNATURE_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("openai:embedding")
        );
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(payload["object"], "list");
        assert_eq!(payload["request_id"], "aliyun-request-1");
        assert_eq!(payload["model"], "qwen3-vl-embedding");
        assert_eq!(payload["data"][0]["object"], "embedding");
        assert_eq!(payload["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));
        assert_eq!(payload["data"][0]["type"], "fusion");
        assert_eq!(payload["usage"]["prompt_tokens"], json!(432));
        assert_eq!(payload["usage"]["completion_tokens"], json!(1));
        assert_eq!(payload["usage"]["total_tokens"], json!(433));

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_converts_multimodal_payload_to_aliyun_embedding_provider() {
        embeddings_route_converts_multimodal_payload_to_aliyun_embedding_provider_impl().await;
    }

    async fn embeddings_route_converts_multimodal_payload_to_aliyun_embedding_provider_impl() {
        let expected_contents = json!([
            { "text": "white running shoes" },
            { "image": "https://example.com/shoe.png" },
            { "multi_images": ["https://example.com/a.png", "https://example.com/b.png"] }
        ]);
        let gateway = build_router_with_state(
            aliyun_embedding_success_state().with_execution_runtime_sync_override_for_testkit(
                aliyun_embedding_conversion_scripted_sync_execution(
                    expected_contents.clone(),
                    Some(json!({ "res_level": 2, "max_video_frames": 64 })),
                ),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-aliyun-embedding-success",
            )
            .json(&json!({
                "model": "qwen3-vl-embedding",
                "input": expected_contents,
                "parameters": {
                    "res_level": 2,
                    "max_video_frames": 64
                }
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(payload["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));
        assert_eq!(payload["data"][0]["type"], "fusion");

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_skips_openai_candidate_for_multimodal_payload() {
        embeddings_route_skips_openai_candidate_for_multimodal_payload_impl().await;
    }

    async fn embeddings_route_skips_openai_candidate_for_multimodal_payload_impl() {
        let expected_contents = json!([
            { "text": "white running shoes" },
            { "image": "https://example.com/shoe.png" }
        ]);
        let gateway = build_router_with_state(
            mixed_embedding_success_state().with_execution_runtime_sync_override_for_testkit(
                aliyun_embedding_conversion_scripted_sync_execution(
                    expected_contents.clone(),
                    Some(json!({ "enable_fusion": true })),
                ),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-mixed-embedding-success",
            )
            .json(&json!({
                "model": "qwen3-vl-embedding",
                "input": expected_contents,
                "parameters": {
                    "enable_fusion": true
                }
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(payload["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));
        assert_eq!(payload["data"][0]["type"], "fusion");

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_converts_fusion_payload_to_aliyun_embedding_provider() {
        embeddings_route_converts_fusion_payload_to_aliyun_embedding_provider_impl().await;
    }

    async fn embeddings_route_converts_fusion_payload_to_aliyun_embedding_provider_impl() {
        let expected_contents = json!([
            {
                "text": "white running shoes",
                "image": "https://example.com/shoe.png"
            },
            { "video": "https://example.com/demo.mp4" }
        ]);
        let gateway = build_router_with_state(
            aliyun_embedding_success_state().with_execution_runtime_sync_override_for_testkit(
                aliyun_embedding_conversion_scripted_sync_execution(
                    expected_contents.clone(),
                    Some(json!({ "enable_fusion": true })),
                ),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-aliyun-embedding-success",
            )
            .json(&json!({
                "model": "qwen3-vl-embedding",
                "input": expected_contents,
                "parameters": {
                    "enable_fusion": true
                }
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(payload["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));
        assert_eq!(payload["data"][0]["type"], "fusion");

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn gemini_embed_content_route_uses_native_gemini_embedding_provider() {
        gemini_embed_content_route_uses_native_gemini_embedding_provider_impl().await;
    }

    async fn gemini_embed_content_route_uses_native_gemini_embedding_provider_impl() {
        let gateway = build_router_with_state(
            gemini_embedding_success_state("gemini:embedding")
                .with_execution_runtime_sync_override_for_testkit(
                    gemini_embedding_native_scripted_sync_execution(),
                ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!(
                "{gateway_url}/v1beta/models/gemini-embedding-2-preview:embedContent"
            ))
            .header("x-goog-api-key", "sk-gemini-embedding-success")
            .json(&json!({
                "content": {
                    "parts": [{"text": "hello"}]
                }
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(CONTROL_ENDPOINT_SIGNATURE_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("gemini:embedding")
        );
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(payload["embedding"]["values"], json!([0.1, 0.2, 0.3]));
        assert_eq!(payload["model"], "gemini-embedding-2-preview");

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_accepts_all_canonical_input_shapes() {
        embeddings_route_accepts_all_canonical_input_shapes_impl().await;
    }

    async fn embeddings_route_accepts_all_canonical_input_shapes_impl() {
        let gateway = build_router_with_state(
            embedding_success_state().with_execution_runtime_sync_override_for_testkit(
                embedding_scripted_sync_execution(),
            ),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();

        for input in [
            json!("hello"),
            json!(["hello", "world"]),
            json!([1, 2, 3]),
            json!([[1, 2], [3, 4]]),
        ] {
            let response = client
                .post(format!("{gateway_url}/v1/embeddings"))
                .header(http::header::AUTHORIZATION, "Bearer sk-embedding-success")
                .json(&json!({
                    "model": "text-embedding-3-small",
                    "input": input
                }))
                .send()
                .await
                .expect("request should succeed");

            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(
                response
                    .headers()
                    .get(CONTROL_ENDPOINT_SIGNATURE_HEADER)
                    .and_then(|value| value.to_str().ok()),
                Some("openai:embedding")
            );
            let payload: serde_json::Value = response.json().await.expect("body should parse");
            assert_eq!(payload["data"][0]["embedding"], json!([0.1, 0.2, 0.3]));
        }

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_rejects_invalid_local_payloads() {
        embeddings_route_rejects_invalid_local_payloads_impl().await;
    }

    async fn embeddings_route_rejects_invalid_local_payloads_impl() {
        let gateway = build_router_with_state(admin_state());
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();
        let cases = [
            ("{", "Embedding request JSON body is invalid"),
            (
                r#"{"input":"hello"}"#,
                "Embedding request model is required",
            ),
            (
                r#"{"model":"text-embedding-3-small","input":[]}"#,
                "Embedding request input is required",
            ),
            (
                r#"{"model":"text-embedding-3-small","messages":[]}"#,
                "Embedding request must use input, not chat messages",
            ),
            (
                r#"{"model":" ","input":"hello"}"#,
                "Embedding request model is required",
            ),
            (
                r#"{"model":"text-embedding-3-small","input":[[1],[]]}"#,
                "Embedding request input is required",
            ),
            (
                r#"{"model":"text-embedding-3-small","input":[{}]}"#,
                "Embedding request input is required",
            ),
            (
                r#"{"model":"text-embedding-3-small","input":[{"image":" "} ]}"#,
                "Embedding request input is required",
            ),
            (
                r#"{"model":"text-embedding-3-small","input":"hello","stream":true}"#,
                "Embedding requests do not support streaming",
            ),
        ];

        for (body, expected_detail) in cases {
            let response = client
                .post(format!("{gateway_url}/v1/embeddings"))
                .header(http::header::CONTENT_TYPE, "application/json")
                .body(body)
                .send()
                .await
                .expect("request should succeed");

            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            let payload: serde_json::Value = response.json().await.expect("body should parse");
            assert_eq!(payload["detail"], expected_detail);
        }

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_rejects_non_json_content_type() {
        embeddings_route_rejects_non_json_content_type_impl().await;
    }

    async fn embeddings_route_rejects_non_json_content_type_impl() {
        let gateway = build_router_with_state(admin_state());
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(http::header::CONTENT_TYPE, "text/plain")
            .body(r#"{"model":"text-embedding-3-small","input":"hello"}"#)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(
            payload["detail"],
            "Embedding request content-type must be application/json"
        );

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_rejects_chat_only_model() {
        embeddings_route_rejects_chat_only_model_impl().await;
    }

    async fn embeddings_route_rejects_chat_only_model_impl() {
        let mut snapshot =
            sample_currently_usable_auth_snapshot("key-embedding-1", "user-embedding-1");
        snapshot.user_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.api_key_allowed_api_formats = Some(vec!["openai:embedding".to_string()]);
        snapshot.user_allowed_models = Some(vec!["text-embedding-3-small".to_string()]);
        snapshot.api_key_allowed_models = Some(vec!["text-embedding-3-small".to_string()]);
        let repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-embedding-model-guard")),
            snapshot,
        )]));
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_auth_api_key_reader_for_tests(repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-embedding-model-guard",
            )
            .json(&json!({
                "model": "gpt-5",
                "input": "hello"
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(
            payload["error"]["message"],
            "当前用户、用户组或密钥的访问控制策略不允许访问模型 gpt-5"
        );

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn embeddings_route_rejects_chat_only_api_format() {
        embeddings_route_rejects_chat_only_api_format_impl().await;
    }

    async fn embeddings_route_rejects_chat_only_api_format_impl() {
        let mut snapshot =
            sample_currently_usable_auth_snapshot("key-embedding-2", "user-embedding-2");
        snapshot.user_allowed_api_formats = Some(vec!["openai:chat".to_string()]);
        snapshot.api_key_allowed_api_formats = Some(vec!["openai:chat".to_string()]);
        let repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-embedding-format-guard")),
            snapshot,
        )]));
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_auth_api_key_reader_for_tests(repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/embeddings"))
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-embedding-format-guard",
            )
            .json(&json!({
                "model": "text-embedding-3-small",
                "input": "hello"
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(
            payload["error"]["message"],
            "当前用户、用户组或密钥的访问控制策略不允许访问 openai:embedding 格式"
        );

        gateway_handle.abort();
    }
}

mod rerank {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use aether_contracts::{ExecutionPlan, ExecutionResult, ResponseBody};
    use aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow;
    use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
    use http::StatusCode;
    use serde_json::json;

    use aether_contracts::headers::CONTROL_ENDPOINT_SIGNATURE_HEADER;
    use aether_gateway_data::GatewayDataState;
    use aether_integration_tests::support::control_misc_support::*;

    fn rerank_success_state() -> AppState {
        let mut snapshot =
            sample_currently_usable_auth_snapshot("key-rerank-success", "user-rerank-success");
        snapshot.user_allowed_providers = None;
        snapshot.api_key_allowed_providers = None;
        snapshot.user_allowed_api_formats = Some(vec!["openai:rerank".to_string()]);
        snapshot.api_key_allowed_api_formats = Some(vec!["openai:rerank".to_string()]);
        snapshot.user_allowed_models = Some(vec!["bge-reranker-base".to_string()]);
        snapshot.api_key_allowed_models = Some(vec!["bge-reranker-base".to_string()]);
        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-rerank-success")),
            snapshot,
        )]));
        let candidate_repository =
            Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
                rerank_candidate_row(),
            ]));
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![sample_provider("provider-rerank", "OpenAI Rerank", 1)],
            vec![sample_endpoint(
                "endpoint-rerank",
                "provider-rerank",
                "openai:rerank",
                "https://api.openai.example",
            )],
            vec![sample_bound_key(
                "key-upstream-rerank",
                "provider-rerank",
                "openai:rerank",
                "sk-upstream-rerank",
            )],
        ));
        let data_state =
            GatewayDataState::with_provider_catalog_and_minimal_candidate_selection_for_tests(
                provider_catalog_repository,
                candidate_repository,
            )
            .with_auth_api_key_reader(auth_repository)
            .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY);

        admin_state().with_data_state_for_tests(data_state)
    }

    fn rerank_candidate_row() -> StoredMinimalCandidateSelectionRow {
        StoredMinimalCandidateSelectionRow {
            provider_id: "provider-rerank".to_string(),
            provider_name: "OpenAI Rerank".to_string(),
            provider_type: "custom".to_string(),
            provider_priority: 1,
            provider_is_active: true,
            endpoint_id: "endpoint-rerank".to_string(),
            endpoint_api_format: "openai:rerank".to_string(),
            endpoint_api_family: Some("openai".to_string()),
            endpoint_kind: Some("rerank".to_string()),
            endpoint_is_active: true,
            key_id: "key-upstream-rerank".to_string(),
            key_name: "default".to_string(),
            key_auth_type: "api_key".to_string(),
            key_is_active: true,
            key_api_formats: Some(vec!["openai:rerank".to_string()]),
            key_allowed_models: None,
            key_capabilities: None,
            key_internal_priority: 50,
            key_global_priority_by_format: None,
            model_id: "model-rerank-base".to_string(),
            global_model_id: "global-rerank-base".to_string(),
            global_model_name: "bge-reranker-base".to_string(),
            global_model_mappings: None,
            global_model_supports_streaming: Some(false),
            model_provider_model_name: "upstream-rerank".to_string(),
            model_provider_model_mappings: None,
            model_supports_streaming: Some(false),
            model_is_active: true,
            model_is_available: true,
        }
    }

    fn assert_rerank_execution_plan(plan: &ExecutionPlan) {
        assert_eq!(plan.client_api_format, "openai:rerank");
        assert_eq!(plan.provider_api_format, "openai:rerank");
        assert_eq!(plan.method, "POST");
        assert_eq!(plan.url, "https://api.openai.example/rerank");
        assert_eq!(plan.model_name.as_deref(), Some("bge-reranker-base"));
        let body = plan.body.json_body.as_ref().expect("json request body");
        assert_eq!(body["model"], "upstream-rerank");
        assert_eq!(body["query"], "hello");
        assert_eq!(body["documents"], json!(["hello world", "goodbye"]));
        assert_eq!(body["top_n"], 1);
    }

    fn rerank_execution_result(plan: &ExecutionPlan) -> ExecutionResult {
        ExecutionResult {
            request_id: plan.request_id.clone(),
            candidate_id: plan.candidate_id.clone(),
            status_code: 200,
            headers: BTreeMap::from([("content-type".to_string(), "application/json".to_string())]),
            response_observation: None,
            body: Some(ResponseBody {
                json_body: Some(json!({
                    "model": "upstream-rerank",
                    "results": [
                        {"index": 0, "relevance_score": 0.98, "document": {"text": "hello world"}}
                    ],
                    "usage": {"total_tokens": 8}
                })),
                body_bytes_b64: None,
            }),
            telemetry: None,
            error: None,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rerank_route_accepts_openai_payload() {
        rerank_route_accepts_openai_payload_impl().await;
    }

    async fn rerank_route_accepts_openai_payload_impl() {
        let gateway = build_router_with_state(
            rerank_success_state().with_execution_runtime_sync_override_for_testkit(|plan| {
                assert_rerank_execution_plan(plan);
                Ok(rerank_execution_result(plan))
            }),
        );
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/rerank"))
            .header(http::header::AUTHORIZATION, "Bearer sk-rerank-success")
            .json(&json!({
                "model": "bge-reranker-base",
                "query": "hello",
                "documents": ["hello world", "goodbye"],
                "top_n": 1,
                "return_documents": true
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(CONTROL_ENDPOINT_SIGNATURE_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("openai:rerank")
        );
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(payload["results"][0]["index"], 0);
        assert_eq!(payload["results"][0]["relevance_score"], 0.98);

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rerank_route_rejects_invalid_local_payloads() {
        rerank_route_rejects_invalid_local_payloads_impl().await;
    }

    async fn rerank_route_rejects_invalid_local_payloads_impl() {
        let gateway = build_router_with_state(admin_state());
        let (gateway_url, gateway_handle) = start_server(gateway).await;
        let client = reqwest::Client::new();
        let cases = [
            ("{", "Rerank request JSON body is invalid"),
            (
                r#"{"query":"hello","documents":["doc"]}"#,
                "Rerank request model is required",
            ),
            (
                r#"{"model":"bge-reranker-base","documents":["doc"]}"#,
                "Rerank request query is required",
            ),
            (
                r#"{"model":"bge-reranker-base","query":"hello","documents":[]}"#,
                "Rerank request documents are required",
            ),
            (
                r#"{"model":"bge-reranker-base","query":"hello","messages":[]}"#,
                "Rerank request must use query/documents, not chat messages",
            ),
            (
                r#"{"model":"bge-reranker-base","query":"hello","documents":["doc"],"top_n":0}"#,
                "Rerank request top_n must be a positive integer",
            ),
            (
                r#"{"model":"bge-reranker-base","query":"hello","documents":["doc"],"stream":true}"#,
                "Rerank requests do not support streaming",
            ),
        ];

        for (body, expected_detail) in cases {
            let response = client
                .post(format!("{gateway_url}/v1/rerank"))
                .header(http::header::CONTENT_TYPE, "application/json")
                .body(body)
                .send()
                .await
                .expect("request should succeed");

            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            let payload: serde_json::Value = response.json().await.expect("body should parse");
            assert_eq!(payload["detail"], expected_detail);
        }

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rerank_route_rejects_non_json_content_type() {
        rerank_route_rejects_non_json_content_type_impl().await;
    }

    async fn rerank_route_rejects_non_json_content_type_impl() {
        let gateway = build_router_with_state(admin_state());
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/rerank"))
            .header(http::header::CONTENT_TYPE, "text/plain")
            .body(r#"{"model":"bge-reranker-base","query":"hello","documents":["doc"]}"#)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(
            payload["detail"],
            "Rerank request content-type must be application/json"
        );

        gateway_handle.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rerank_route_rejects_chat_only_api_format() {
        rerank_route_rejects_chat_only_api_format_impl().await;
    }

    async fn rerank_route_rejects_chat_only_api_format_impl() {
        let mut snapshot = sample_currently_usable_auth_snapshot("key-rerank-2", "user-rerank-2");
        snapshot.user_allowed_api_formats = Some(vec!["openai:chat".to_string()]);
        snapshot.api_key_allowed_api_formats = Some(vec!["openai:chat".to_string()]);
        let repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-rerank-format-guard")),
            snapshot,
        )]));
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_auth_api_key_reader_for_tests(repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/rerank"))
            .header(http::header::AUTHORIZATION, "Bearer sk-rerank-format-guard")
            .json(&json!({
                "model": "bge-reranker-base",
                "query": "hello",
                "documents": ["doc"]
            }))
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(
            payload["error"]["message"],
            "当前用户、用户组或密钥的访问控制策略不允许访问 openai:rerank 格式"
        );

        gateway_handle.abort();
    }
}

mod routing {
    use std::sync::{Arc, Mutex};

    use axum::body::Body;
    use axum::routing::any;
    use axum::{extract::Request, Router};
    use http::StatusCode;

    use aether_contracts::headers::{
        CONTROL_ENDPOINT_SIGNATURE_HEADER, CONTROL_ROUTE_CLASS_HEADER, TRACE_ID_HEADER,
    };
    use aether_gateway_data::GatewayDataState;
    use aether_integration_tests::support::control_misc_support::*;

    #[tokio::test]
    async fn gateway_handles_models_support_routes_locally_with_public_support_control_headers() {
        let upstream_hits = Arc::new(Mutex::new(0usize));
        let upstream_hits_clone = Arc::clone(&upstream_hits);
        let upstream = Router::new().route(
            "/v1/models",
            any(move |_request: Request| {
                let upstream_hits_inner = Arc::clone(&upstream_hits_clone);
                async move {
                    *upstream_hits_inner.lock().expect("mutex should lock") += 1;
                    (
                        StatusCode::OK,
                        Body::from("{\"object\":\"list\",\"data\":[]}"),
                    )
                }
            }),
        );

        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-test-models")),
            sample_currently_usable_auth_snapshot("key-models-1", "user-models-1"),
        )]));

        let (_upstream_url, upstream_handle) = start_server(upstream).await;
        let gateway = build_router_with_state(admin_state().with_data_state_for_tests(
            GatewayDataState::with_auth_api_key_reader_for_tests(auth_repository),
        ));
        let (gateway_url, gateway_handle) = start_server(gateway).await;

        let response = reqwest::Client::new()
            .get(format!("{gateway_url}/v1/models?limit=20"))
            .header(http::header::AUTHORIZATION, "Bearer sk-test-models")
            .header(TRACE_ID_HEADER, "trace-models-123")
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
        assert_eq!(
            response
                .headers()
                .get(CONTROL_ROUTE_CLASS_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("public_support")
        );
        assert_eq!(
            response
                .headers()
                .get(CONTROL_ENDPOINT_SIGNATURE_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("openai:chat")
        );
        assert_eq!(
            response
                .headers()
                .get(TRACE_ID_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("trace-models-123")
        );
        let payload: serde_json::Value = response.json().await.expect("body should parse");
        assert_eq!(
            payload["detail"],
            "public support route not implemented in rust frontdoor"
        );
        assert_eq!(payload["route_family"], "models");
        assert_eq!(payload["route_kind"], "list");
        assert_eq!(*upstream_hits.lock().expect("mutex should lock"), 0);

        gateway_handle.abort();
        upstream_handle.abort();
    }
}
