//! OpenAI chat sync execution scenarios migrated out of the gateway
//! crate's `tests/ai_execute/sync`.
//!
//! These drive the real gateway router with in-memory data states and a
//! scripted in-process sync execution runtime (no `/v1/execute` HTTP mock), and
//! keep the upstream probes to assert a public-route hit count of zero.

use aether_integration_tests::support::ai_execute_sync_support::*;

use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_skips_unsupported_local_openai_chat_sync_candidate_before_trying_next_one() {
    gateway_skips_unsupported_local_openai_chat_sync_candidate_before_trying_next_one_impl().await
}

async fn gateway_skips_unsupported_local_openai_chat_sync_candidate_before_trying_next_one_impl() {
    #[derive(Debug, Clone)]
    struct SeenExecutionRuntimeSyncRequest {
        trace_id: String,
        url: String,
        model: String,
        authorization: String,
    }

    fn sample_candidate_row() -> StoredMinimalCandidateSelectionRow {
        minimal_candidate_row(&CandidateRowSpec {
            id_suffix: "openai-skip-local-1",
            provider_name: "openai",
            provider_type: "custom",
            api_format: "openai:chat",
            api_family: "openai",
            endpoint_kind: Some("chat"),
            key_name: "prod",
            key_auth_type: "api_key",
            global_model_name: "gpt-5",
            upstream_model: "gpt-5-upstream",
        })
    }

    fn sample_provider_catalog_provider() -> StoredProviderCatalogProvider {
        StoredProviderCatalogProvider::new(
            "provider-openai-skip-local-1".to_string(),
            "openai".to_string(),
            Some("https://example.com".to_string()),
            "custom".to_string(),
        )
        .expect("provider should build")
        .with_transport_fields(
            true,
            false,
            false,
            None,
            Some(1),
            None,
            Some(20.0),
            None,
            None,
        )
    }

    fn sample_provider_catalog_endpoint() -> StoredProviderCatalogEndpoint {
        StoredProviderCatalogEndpoint::new(
            "endpoint-openai-skip-local-1".to_string(),
            "provider-openai-skip-local-1".to_string(),
            "openai:chat".to_string(),
            Some("openai".to_string()),
            Some("chat".to_string()),
            true,
        )
        .expect("endpoint should build")
        .with_transport_fields(
            "https://api.openai.skip.example".to_string(),
            None,
            None,
            Some(1),
            None,
            None,
            None,
            None,
        )
        .expect("endpoint transport should build")
    }

    fn sample_provider_catalog_key() -> StoredProviderCatalogKey {
        StoredProviderCatalogKey::new(
            "key-openai-skip-local-1".to_string(),
            "provider-openai-skip-local-1".to_string(),
            "prod".to_string(),
            "api_key".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_transport_fields(
            Some(serde_json::json!(["openai:chat"])),
            seal_catalog_api_key(
                "provider-openai-skip-local-1",
                "key-openai-skip-local-1",
                "sk-upstream-openai",
            ),
            None,
            None,
            Some(serde_json::json!({"openai:chat": 1})),
            None,
            None,
            None,
            None,
        )
        .expect("key transport should build")
    }

    let seen_execution_runtime = Arc::new(Mutex::new(None::<SeenExecutionRuntimeSyncRequest>));
    let seen_execution_runtime_clone = Arc::clone(&seen_execution_runtime);

    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new().route(
        "/v1/chat/completions",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-skip-local")),
        sample_auth_snapshot("api-key-openai-skip-local-1", "user-openai-skip-local-1"),
    )]));
    let mut backup_candidate_row = sample_candidate_row();
    backup_candidate_row.provider_id = "provider-openai-skip-local-2".to_string();
    backup_candidate_row.endpoint_id = "endpoint-openai-skip-local-2".to_string();
    backup_candidate_row.key_id = "key-openai-skip-local-2".to_string();
    backup_candidate_row.key_name = "backup".to_string();
    backup_candidate_row.key_internal_priority = 6;
    backup_candidate_row.key_global_priority_by_format =
        Some(serde_json::json!({"openai:chat": 2}));
    backup_candidate_row.model_id = "model-openai-skip-local-2".to_string();
    backup_candidate_row.global_model_id = "global-model-openai-skip-local-2".to_string();
    backup_candidate_row.model_provider_model_name = "gpt-5-upstream-backup".to_string();
    backup_candidate_row.model_provider_model_mappings = Some(vec![StoredProviderModelMapping {
        name: "gpt-5-upstream-backup".to_string(),
        priority: 1,
        api_formats: Some(vec!["openai:chat".to_string()]),
        endpoint_ids: None,
        operations: None,
    }]);
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_candidate_row(),
            backup_candidate_row,
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let mut unsupported_provider = sample_provider_catalog_provider();
    unsupported_provider.provider_type = "codex".to_string();
    let mut supported_provider = sample_provider_catalog_provider();
    supported_provider.id = "provider-openai-skip-local-2".to_string();
    let mut unsupported_endpoint = sample_provider_catalog_endpoint();
    unsupported_endpoint.base_url = "https://chatgpt.com/backend-api/codex".to_string();
    let mut supported_endpoint = sample_provider_catalog_endpoint();
    supported_endpoint.id = "endpoint-openai-skip-local-2".to_string();
    supported_endpoint.provider_id = "provider-openai-skip-local-2".to_string();
    supported_endpoint.base_url = "https://api.openai.backup.example".to_string();
    let unsupported_key = sample_provider_catalog_key();
    let mut supported_key = sample_provider_catalog_key();
    supported_key.id = "key-openai-skip-local-2".to_string();
    supported_key.provider_id = "provider-openai-skip-local-2".to_string();
    supported_key.name = "backup".to_string();
    supported_key.encrypted_api_key = Some(seal_catalog_api_key(
        "provider-openai-skip-local-2",
        "key-openai-skip-local-2",
        "sk-upstream-openai-backup",
    ));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![unsupported_provider, supported_provider],
        vec![unsupported_endpoint, supported_endpoint],
        vec![unsupported_key, supported_key],
    ));

    let (_upstream_url, _upstream_handle) = start_server(upstream).await;
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_testkit(move |plan| {
            *seen_execution_runtime_clone
                .lock()
                .expect("mutex should lock") = Some(SeenExecutionRuntimeSyncRequest {
                trace_id: plan.request_id.clone(),
                url: plan.url.clone(),
                model: plan
                    .body
                    .json_body
                    .as_ref()
                    .and_then(|value| value.get("model"))
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string(),
                authorization: plan
                    .headers
                    .get("authorization")
                    .cloned()
                    .unwrap_or_default(),
            });
            Ok(serde_json::from_value(json!({
                "request_id": "trace-openai-chat-skip-local-123",
                "status_code": 200,
                "headers": {
                    "content-type": "application/json"
                },
                "body": {
                    "json_body": {
                        "id": "chatcmpl-local-skip-123",
                        "object": "chat.completion",
                        "model": "gpt-5-upstream-backup",
                        "choices": [],
                        "usage": {
                            "prompt_tokens": 2,
                            "completion_tokens": 3,
                            "total_tokens": 5
                        }
                    }
                },
                "telemetry": {
                    "elapsed_ms": 25
                }
            }))
            .expect("scripted execution result should deserialize"))
        })
        .with_data_state_for_testkit(
        aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests(
            auth_repository,
            candidate_selection_repository,
            provider_catalog_repository,
            Arc::clone(&request_candidate_repository),
            DEV_ENCRYPTION_KEY,
        )
        .with_system_config_values_for_tests(vec![(
            "provider_priority_mode".to_string(),
            json!("global_key"),
        )]),
    );
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, _gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-skip-local",
        )
        .header(TRACE_ID_HEADER, "trace-openai-chat-skip-local-123")
        .body("{\"model\":\"gpt-5\",\"messages\":[]}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(EXECUTION_PATH_HEADER)
            .and_then(|value| value.to_str().ok()),
        Some(EXECUTION_PATH_EXECUTION_RUNTIME_SYNC)
    );
    let response_json: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(response_json["model"], "gpt-5-upstream-backup");

    let seen_execution_runtime_request = seen_execution_runtime
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("execution runtime sync should be captured");
    assert_eq!(
        seen_execution_runtime_request.trace_id,
        "trace-openai-chat-skip-local-123"
    );
    assert_eq!(
        seen_execution_runtime_request.url,
        "https://api.openai.backup.example/chat/completions"
    );
    assert_eq!(
        seen_execution_runtime_request.model,
        "gpt-5-upstream-backup"
    );
    assert_eq!(
        seen_execution_runtime_request.authorization,
        "Bearer sk-upstream-openai-backup"
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-openai-chat-skip-local-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 2);
    let skipped_candidate = stored_candidates
        .iter()
        .find(|candidate| candidate.candidate_index == 0)
        .expect("skipped candidate should exist");
    assert_eq!(skipped_candidate.status, RequestCandidateStatus::Skipped);
    assert_eq!(
        skipped_candidate.skip_reason.as_deref(),
        Some("transport_provider_type_unsupported")
    );
    assert!(skipped_candidate.started_at.is_none());
    assert!(skipped_candidate.finished_at.is_some());
    let successful_candidate = stored_candidates
        .iter()
        .find(|candidate| candidate.candidate_index == 1)
        .expect("successful candidate should exist");
    assert_eq!(successful_candidate.status, RequestCandidateStatus::Success);

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_surfaces_local_execution_runtime_miss_reason_when_all_openai_chat_candidates_are_skipped(
) {
    gateway_surfaces_local_execution_runtime_miss_reason_when_all_openai_chat_candidates_are_skipped_impl().await
}

async fn gateway_surfaces_local_execution_runtime_miss_reason_when_all_openai_chat_candidates_are_skipped_impl(
) {
    fn sample_candidate_row() -> StoredMinimalCandidateSelectionRow {
        minimal_candidate_row(&CandidateRowSpec {
            id_suffix: "openai-local-miss-1",
            provider_name: "openai",
            provider_type: "custom",
            api_format: "openai:chat",
            api_family: "openai",
            endpoint_kind: Some("chat"),
            key_name: "prod",
            key_auth_type: "api_key",
            global_model_name: "gpt-5",
            upstream_model: "gpt-5-upstream",
        })
    }

    fn sample_provider_catalog_provider() -> StoredProviderCatalogProvider {
        StoredProviderCatalogProvider::new(
            "provider-openai-local-miss-1".to_string(),
            "openai".to_string(),
            Some("https://example.com".to_string()),
            "custom".to_string(),
        )
        .expect("provider should build")
        .with_transport_fields(
            true,
            false,
            false,
            None,
            Some(1),
            None,
            Some(20.0),
            None,
            None,
        )
    }

    fn sample_provider_catalog_endpoint() -> StoredProviderCatalogEndpoint {
        StoredProviderCatalogEndpoint::new(
            "endpoint-openai-local-miss-1".to_string(),
            "provider-openai-local-miss-1".to_string(),
            "openai:chat".to_string(),
            Some("openai".to_string()),
            Some("chat".to_string()),
            true,
        )
        .expect("endpoint should build")
        .with_transport_fields(
            "https://chatgpt.com/backend-api/codex".to_string(),
            None,
            None,
            Some(1),
            None,
            None,
            None,
            None,
        )
        .expect("endpoint transport should build")
    }

    fn sample_provider_catalog_key() -> StoredProviderCatalogKey {
        StoredProviderCatalogKey::new(
            "key-openai-local-miss-1".to_string(),
            "provider-openai-local-miss-1".to_string(),
            "prod".to_string(),
            "api_key".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_transport_fields(
            Some(serde_json::json!(["openai:chat"])),
            seal_catalog_api_key(
                "provider-openai-local-miss-1",
                "key-openai-local-miss-1",
                "sk-upstream-openai",
            ),
            None,
            None,
            Some(serde_json::json!({"openai:chat": 1})),
            None,
            None,
            None,
            None,
        )
        .expect("key transport should build")
    }

    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);
    let upstream = Router::new().route(
        "/v1/chat/completions",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-local-miss")),
        sample_auth_snapshot("api-key-openai-local-miss-1", "user-openai-local-miss-1"),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_candidate_row(),
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let mut unsupported_provider = sample_provider_catalog_provider();
    unsupported_provider.provider_type = "codex".to_string();
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![unsupported_provider],
        vec![sample_provider_catalog_endpoint()],
        vec![sample_provider_catalog_key()],
    ));

    let (_upstream_url, _upstream_handle) = start_server(upstream).await;
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(
            aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                DEV_ENCRYPTION_KEY,
            ),
        );
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, _gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-local-miss",
        )
        .header(TRACE_ID_HEADER, "trace-openai-chat-local-miss-123")
        .body("{\"model\":\"gpt-5\",\"messages\":[]}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        response
            .headers()
            .get(EXECUTION_PATH_HEADER)
            .and_then(|value| value.to_str().ok()),
        Some(EXECUTION_PATH_LOCAL_EXECUTION_RUNTIME_MISS)
    );
    assert_eq!(
        response
            .headers()
            .get(LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER)
            .and_then(|value| value.to_str().ok()),
        Some("all_candidates_skipped")
    );
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["error"]["type"], "http_error");
    assert_eq!(
        payload["error"]["message"],
        "没有可用提供商支持模型 gpt-5 的同步请求"
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-openai-chat-local-miss-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Skipped);
    assert_eq!(
        stored_candidates[0].skip_reason.as_deref(),
        Some("transport_provider_type_unsupported")
    );
    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_retries_next_local_openai_chat_sync_candidate_after_auth_failure() {
    gateway_retries_next_local_openai_chat_sync_candidate_after_auth_failure_impl().await
}

async fn gateway_retries_next_local_openai_chat_sync_candidate_after_auth_failure_impl() {
    #[derive(Debug, Clone)]
    struct SeenExecutionRuntimeSyncRequest {
        trace_id: String,
        url: String,
        model: String,
        authorization: String,
    }

    fn sample_candidate_row(
        provider_id: &str,
        endpoint_id: &str,
        key_id: &str,
        provider_priority: i32,
        global_priority: i32,
        mapped_model: &str,
    ) -> StoredMinimalCandidateSelectionRow {
        StoredMinimalCandidateSelectionRow {
            provider_id: provider_id.to_string(),
            provider_name: "openai".to_string(),
            provider_type: "custom".to_string(),
            provider_priority,
            provider_is_active: true,
            endpoint_id: endpoint_id.to_string(),
            endpoint_api_format: "openai:chat".to_string(),
            endpoint_api_family: Some("openai".to_string()),
            endpoint_kind: Some("chat".to_string()),
            endpoint_is_active: true,
            key_id: key_id.to_string(),
            key_name: "prod".to_string(),
            key_auth_type: "api_key".to_string(),
            key_is_active: true,
            key_api_formats: Some(vec!["openai:chat".to_string()]),
            key_allowed_models: None,
            key_capabilities: None,
            key_internal_priority: 5,
            key_global_priority_by_format: Some(
                serde_json::json!({"openai:chat": global_priority}),
            ),
            model_id: format!("model-{provider_id}"),
            global_model_id: "global-model-openai-sync-failover".to_string(),
            global_model_name: "gpt-5".to_string(),
            global_model_mappings: None,
            global_model_supports_streaming: Some(true),
            model_provider_model_name: mapped_model.to_string(),
            model_provider_model_mappings: Some(vec![StoredProviderModelMapping {
                name: mapped_model.to_string(),
                priority: 1,
                api_formats: Some(vec!["openai:chat".to_string()]),
                endpoint_ids: None,
                operations: None,
            }]),
            model_supports_streaming: Some(true),
            model_is_active: true,
            model_is_available: true,
        }
    }

    fn sample_provider_catalog_provider(
        provider_id: &str,
        provider_name: &str,
    ) -> StoredProviderCatalogProvider {
        StoredProviderCatalogProvider::new(
            provider_id.to_string(),
            provider_name.to_string(),
            Some("https://example.com".to_string()),
            "custom".to_string(),
        )
        .expect("provider should build")
        .with_transport_fields(
            true,
            false,
            false,
            None,
            Some(1),
            None,
            Some(20.0),
            None,
            None,
        )
    }

    fn sample_provider_catalog_endpoint(
        endpoint_id: &str,
        provider_id: &str,
        base_url: &str,
    ) -> StoredProviderCatalogEndpoint {
        StoredProviderCatalogEndpoint::new(
            endpoint_id.to_string(),
            provider_id.to_string(),
            "openai:chat".to_string(),
            Some("openai".to_string()),
            Some("chat".to_string()),
            true,
        )
        .expect("endpoint should build")
        .with_transport_fields(
            base_url.to_string(),
            None,
            None,
            Some(1),
            None,
            None,
            None,
            None,
        )
        .expect("endpoint transport should build")
    }

    fn sample_provider_catalog_key(
        key_id: &str,
        provider_id: &str,
        secret: &str,
        global_priority: i32,
    ) -> StoredProviderCatalogKey {
        StoredProviderCatalogKey::new(
            key_id.to_string(),
            provider_id.to_string(),
            "prod".to_string(),
            "api_key".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_transport_fields(
            Some(serde_json::json!(["openai:chat"])),
            seal_catalog_api_key(provider_id, key_id, secret),
            None,
            None,
            Some(serde_json::json!({"openai:chat": global_priority})),
            None,
            None,
            None,
            None,
        )
        .expect("key transport should build")
    }

    let seen_execution_runtime =
        Arc::new(Mutex::new(Vec::<SeenExecutionRuntimeSyncRequest>::new()));
    let seen_execution_runtime_clone = Arc::clone(&seen_execution_runtime);

    let execution_runtime_hits = Arc::new(Mutex::new(0usize));
    let execution_runtime_hits_clone = Arc::clone(&execution_runtime_hits);

    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new().route(
        "/v1/chat/completions",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-local-failover")),
        sample_auth_snapshot(
            "api-key-openai-local-failover-1",
            "user-openai-local-failover-1",
        ),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_candidate_row(
                "provider-openai-local-primary",
                "endpoint-openai-local-primary",
                "key-openai-local-primary",
                10,
                1,
                "gpt-5-upstream-primary",
            ),
            sample_candidate_row(
                "provider-openai-local-backup",
                "endpoint-openai-local-backup",
                "key-openai-local-backup",
                20,
                2,
                "gpt-5-upstream-backup",
            ),
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![
            sample_provider_catalog_provider("provider-openai-local-primary", "openai"),
            sample_provider_catalog_provider("provider-openai-local-backup", "openai"),
        ],
        vec![
            sample_provider_catalog_endpoint(
                "endpoint-openai-local-primary",
                "provider-openai-local-primary",
                "https://api.openai.primary.example",
            ),
            sample_provider_catalog_endpoint(
                "endpoint-openai-local-backup",
                "provider-openai-local-backup",
                "https://api.openai.backup.example",
            ),
        ],
        vec![
            sample_provider_catalog_key(
                "key-openai-local-primary",
                "provider-openai-local-primary",
                "sk-upstream-openai-primary",
                1,
            ),
            sample_provider_catalog_key(
                "key-openai-local-backup",
                "provider-openai-local-backup",
                "sk-upstream-openai-backup",
                2,
            ),
        ],
    ));

    let (_upstream_url, _upstream_handle) = start_server(upstream).await;
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_testkit(move |plan| {
            let mut hits = execution_runtime_hits_clone
                .lock()
                .expect("mutex should lock");
            *hits += 1;
            let attempt = *hits;
            drop(hits);

            seen_execution_runtime_clone
                .lock()
                .expect("mutex should lock")
                .push(SeenExecutionRuntimeSyncRequest {
                    trace_id: plan.request_id.clone(),
                    url: plan.url.clone(),
                    model: plan
                        .body
                        .json_body
                        .as_ref()
                        .and_then(|value| value.get("model"))
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    authorization: plan
                        .headers
                        .get("authorization")
                        .cloned()
                        .unwrap_or_default(),
                });

            // The primary key gets two attempts under the default
            // sticky_key_attempts; both must fail to reach the backup.
            if attempt <= 2 {
                return Ok(serde_json::from_value(json!({
                    "request_id": "trace-openai-chat-local-failover-123",
                    "status_code": 401,
                    "headers": {
                        "content-type": "application/json"
                    },
                    "body": {
                        "json_body": {
                            "error": {
                                "message": "invalid auth token"
                            }
                        }
                    },
                    "telemetry": {
                        "elapsed_ms": 9
                    }
                }))
                .expect("scripted execution result should deserialize"));
            }

            Ok(serde_json::from_value(json!({
                "request_id": "trace-openai-chat-local-failover-123",
                "status_code": 200,
                "headers": {
                    "content-type": "application/json"
                },
                "body": {
                    "json_body": {
                        "id": "chatcmpl-local-failover-123",
                        "object": "chat.completion",
                        "model": "gpt-5-upstream-backup",
                        "choices": [],
                        "usage": {
                            "prompt_tokens": 2,
                            "completion_tokens": 4,
                            "total_tokens": 6
                        }
                    }
                },
                "telemetry": {
                    "elapsed_ms": 19
                }
            }))
            .expect("scripted execution result should deserialize"))
        })
        .with_data_state_for_testkit(
        aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests(
            auth_repository,
            candidate_selection_repository,
            provider_catalog_repository,
            Arc::clone(&request_candidate_repository),
            DEV_ENCRYPTION_KEY,
        )
        .with_system_config_values_for_tests(vec![(
            "provider_priority_mode".to_string(),
            json!("global_key"),
        )]),
    );
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, _gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-local-failover",
        )
        .header(TRACE_ID_HEADER, "trace-openai-chat-local-failover-123")
        .body("{\"model\":\"gpt-5\",\"messages\":[]}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(EXECUTION_PATH_HEADER)
            .and_then(|value| value.to_str().ok()),
        Some(EXECUTION_PATH_EXECUTION_RUNTIME_SYNC)
    );
    let response_json: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(response_json["model"], "gpt-5-upstream-backup");

    let seen_execution_runtime_requests = seen_execution_runtime
        .lock()
        .expect("mutex should lock")
        .clone();
    // Default sticky_key_attempts is 2: the primary key is retried once on
    // the same key, then failover moves to the backup with a single attempt.
    assert_eq!(seen_execution_runtime_requests.len(), 3);
    for primary_request in &seen_execution_runtime_requests[..2] {
        assert_eq!(
            primary_request.trace_id,
            "trace-openai-chat-local-failover-123"
        );
        assert_eq!(
            primary_request.url,
            "https://api.openai.primary.example/chat/completions"
        );
        assert_eq!(
            primary_request.authorization,
            "Bearer sk-upstream-openai-primary"
        );
    }
    assert_eq!(
        seen_execution_runtime_requests[2].url,
        "https://api.openai.backup.example/chat/completions"
    );
    assert_eq!(
        seen_execution_runtime_requests[2].model,
        "gpt-5-upstream-backup"
    );
    assert_eq!(
        seen_execution_runtime_requests[2].authorization,
        "Bearer sk-upstream-openai-backup"
    );
    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-openai-chat-local-failover-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 3);
    for (retry_index, failed_candidate) in stored_candidates[..2].iter().enumerate() {
        assert_eq!(failed_candidate.candidate_index, 0);
        assert_eq!(failed_candidate.retry_index, retry_index as u32);
        assert_eq!(failed_candidate.status, RequestCandidateStatus::Failed);
        assert_eq!(failed_candidate.status_code, Some(401));
        assert!(failed_candidate.error_message.is_some());
        let failed_upstream_response = failed_candidate
            .extra_data
            .as_ref()
            .and_then(|value| value.get("upstream_response"))
            .expect("failed candidate should keep its upstream response");
        assert_eq!(failed_upstream_response["status_code"], json!(401));
        assert_eq!(
            failed_upstream_response["headers"]["content-type"],
            "application/json"
        );
        assert_eq!(
            failed_upstream_response["body"]["error"]["message"],
            "invalid auth token"
        );
    }
    assert_eq!(stored_candidates[2].candidate_index, 1);
    assert_eq!(stored_candidates[2].status, RequestCandidateStatus::Success);
    assert_eq!(stored_candidates[2].status_code, Some(200));

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    assert_eq!(
        *execution_runtime_hits.lock().expect("mutex should lock"),
        3
    );

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[derive(Debug, Clone)]
struct SeenProviderRequest {
    body: serde_json::Value,
    authorization: String,
    accept_encoding: String,
}

fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0).expect("valid test instant")
}

fn auth_snapshot(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    StoredAuthApiKeySnapshot::new(
        user_id.to_string(),
        "alice".to_string(),
        Some("alice@example.com".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        Some(serde_json::json!(["openai"])),
        Some(serde_json::json!(["openai:chat"])),
        Some(serde_json::json!(["gpt-5"])),
        api_key_id.to_string(),
        Some("default".to_string()),
        true,
        false,
        false,
        Some(60),
        Some(5),
        Some(ts(4_102_444_800)),
        Some(serde_json::json!(["openai"])),
        Some(serde_json::json!(["openai:chat"])),
        Some(serde_json::json!(["gpt-5"])),
    )
    .expect("auth snapshot should build")
}

fn auth_export_record(
    snapshot: &StoredAuthApiKeySnapshot,
    key_hash: String,
    feature_settings: Option<serde_json::Value>,
) -> aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord {
    aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord::new(
        snapshot.user_id.clone(),
        snapshot.api_key_id.clone(),
        key_hash,
        None,
        snapshot.api_key_name.clone(),
        snapshot
            .api_key_allowed_providers
            .as_ref()
            .map(|value| serde_json::json!(value)),
        snapshot
            .api_key_allowed_api_formats
            .as_ref()
            .map(|value| serde_json::json!(value)),
        snapshot
            .api_key_allowed_models
            .as_ref()
            .map(|value| serde_json::json!(value)),
        snapshot.api_key_rate_limit,
        snapshot.api_key_concurrent_limit,
        None,
        snapshot.api_key_is_active,
        snapshot.api_key_expires_at,
        false,
        0,
        0,
        0.0,
        snapshot.api_key_is_standalone,
    )
    .expect("auth api key export record should build")
    .with_feature_settings(feature_settings)
}

fn candidate_row(test_id: &str) -> StoredMinimalCandidateSelectionRow {
    StoredMinimalCandidateSelectionRow {
        provider_id: format!("provider-{test_id}"),
        provider_name: "openai".to_string(),
        provider_type: "custom".to_string(),
        provider_priority: 10,
        provider_is_active: true,
        endpoint_id: format!("endpoint-{test_id}"),
        endpoint_api_format: "openai:chat".to_string(),
        endpoint_api_family: Some("openai".to_string()),
        endpoint_kind: Some("chat".to_string()),
        endpoint_is_active: true,
        key_id: format!("key-{test_id}"),
        key_name: "prod".to_string(),
        key_auth_type: "api_key".to_string(),
        key_is_active: true,
        key_api_formats: Some(vec!["openai:chat".to_string()]),
        key_allowed_models: None,
        key_capabilities: None,
        key_internal_priority: 5,
        key_global_priority_by_format: Some(serde_json::json!({"openai:chat": 1})),
        model_id: format!("model-{test_id}"),
        global_model_id: format!("global-model-{test_id}"),
        global_model_name: "gpt-5".to_string(),
        global_model_mappings: None,
        global_model_supports_streaming: Some(true),
        model_provider_model_name: "gpt-5-upstream".to_string(),
        model_provider_model_mappings: Some(vec![StoredProviderModelMapping {
            name: "gpt-5-upstream".to_string(),
            priority: 1,
            api_formats: Some(vec!["openai:chat".to_string()]),
            endpoint_ids: Some(vec![format!("endpoint-{test_id}")]),
            operations: None,
        }]),
        model_supports_streaming: Some(true),
        model_is_active: true,
        model_is_available: true,
    }
}

fn provider(test_id: &str, redaction_enabled: bool) -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        format!("provider-{test_id}"),
        "openai".to_string(),
        Some("https://example.com".to_string()),
        "custom".to_string(),
    )
    .expect("provider should build")
    .with_transport_fields(
        true,
        false,
        true,
        None,
        Some(2),
        None,
        Some(20.0),
        None,
        Some(serde_json::json!({"chat_pii_redaction": {"enabled": redaction_enabled}})),
    )
}

fn endpoint(test_id: &str, base_url: String) -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        format!("endpoint-{test_id}"),
        format!("provider-{test_id}"),
        "openai:chat".to_string(),
        Some("openai".to_string()),
        Some("chat".to_string()),
        true,
    )
    .expect("endpoint should build")
    .with_transport_fields(base_url, None, None, Some(2), None, None, None, None)
    .expect("endpoint transport should build")
}

fn key(test_id: &str) -> StoredProviderCatalogKey {
    StoredProviderCatalogKey::new(
        format!("key-{test_id}"),
        format!("provider-{test_id}"),
        "prod".to_string(),
        "api_key".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(serde_json::json!(["openai:chat"])),
        seal_catalog_api_key(
            &format!("provider-{test_id}"),
            &format!("key-{test_id}"),
            "sk-upstream-pii-redaction",
        ),
        None,
        None,
        Some(serde_json::json!({"openai:chat": 1})),
        None,
        None,
        None,
        None,
    )
    .expect("key transport should build")
}

fn redaction_config(module_enabled: bool) -> Vec<(String, serde_json::Value)> {
    redaction_config_with_rules(module_enabled, redaction_test_rules())
}

fn redaction_config_with_rules(
    module_enabled: bool,
    rules: serde_json::Value,
) -> Vec<(String, serde_json::Value)> {
    vec![
        (
            "module.chat_pii_redaction.enabled".to_string(),
            json!(module_enabled),
        ),
        ("module.chat_pii_redaction.rules".to_string(), rules),
        (
            "module.chat_pii_redaction.cache_ttl_seconds".to_string(),
            json!(300),
        ),
    ]
}

fn redaction_test_rules() -> serde_json::Value {
    json!([
        {
            "id": "email",
            "name": "邮箱",
            "pattern": r"(?i)[A-Z0-9._%+-]{1,64}@[A-Z0-9.-]{1,253}\.[A-Z]{2,63}",
            "enabled": true,
            "features": {"validator": "email"},
            "system": true
        },
        {
            "id": "access_token",
            "name": "Access Token",
            "pattern": r#"(?i)\baccess[_-]?token\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{20,}"#,
            "enabled": true,
            "features": {"validator": "access_token"},
            "system": true
        },
        {
            "id": "secret_key",
            "name": "Secret Key",
            "pattern": r#"(?i)\bsecret[_-]?key\s*[:=]\s*["']?[A-Za-z0-9._~+/=-]{20,}"#,
            "enabled": true,
            "features": {"validator": "secret_key"},
            "system": true
        }
    ])
}

fn chat_pii_redaction_feature_settings(enabled: bool) -> serde_json::Value {
    json!({
        "chat_pii_redaction": {
            "enabled": enabled,
        }
    })
}

fn auth_repository_with_redaction_feature_settings(
    test_id: &str,
    feature_enabled: bool,
) -> Arc<InMemoryAuthApiKeySnapshotRepository> {
    let snapshot = auth_snapshot(&format!("api-key-{test_id}"), &format!("user-{test_id}"));
    let key_hash = hash_api_key(&format!("sk-client-{test_id}"));
    Arc::new(
        InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(key_hash.clone()),
            snapshot.clone(),
        )])
        .with_export_records(vec![auth_export_record(
            &snapshot,
            key_hash,
            Some(chat_pii_redaction_feature_settings(feature_enabled)),
        )]),
    )
}

fn collect_sentinels(text: &str, kind: &str) -> Vec<String> {
    let prefix = format!("<AETHER:{kind}:");
    let mut sentinels = Vec::new();
    let mut offset = 0;
    while let Some(relative_start) = text[offset..].find(&prefix) {
        let start = offset + relative_start;
        let Some(relative_end) = text[start..].find('>') else {
            break;
        };
        let end = start + relative_end + 1;
        sentinels.push(text[start..end].to_string());
        offset = end;
    }
    sentinels
}

async fn run_sync_redaction_case(
    test_id: &str,
    module_enabled: bool,
    feature_enabled: bool,
    provider_response: &'static str,
    request_body: serde_json::Value,
) -> (serde_json::Value, SeenProviderRequest) {
    run_sync_redaction_case_with_system_config(
        test_id,
        feature_enabled,
        provider_response,
        request_body,
        redaction_config(module_enabled),
    )
    .await
}

async fn run_sync_redaction_case_with_system_config(
    test_id: &str,
    feature_enabled: bool,
    provider_response: &'static str,
    request_body: serde_json::Value,
    system_config: Vec<(String, serde_json::Value)>,
) -> (serde_json::Value, SeenProviderRequest) {
    let seen_provider_request = Arc::new(Mutex::new(None::<SeenProviderRequest>));
    let seen_provider_request_clone = Arc::clone(&seen_provider_request);
    let provider_app = Router::new().route(
        "/chat/completions",
        any(move |request: Request| {
            let seen_provider_request_inner = Arc::clone(&seen_provider_request_clone);
            async move {
                let (parts, body) = request.into_parts();
                let raw_body = to_bytes(body, usize::MAX).await.expect("body should read");
                let payload: serde_json::Value =
                    serde_json::from_slice(&raw_body).expect("provider payload should parse");
                let payload_text =
                    serde_json::to_string(&payload).expect("payload should serialize");
                let email_sentinels = collect_sentinels(&payload_text, "EMAIL");
                let access_token_sentinels = collect_sentinels(&payload_text, "ACCESS_TOKEN");
                let secret_key_sentinels = collect_sentinels(&payload_text, "SECRET_KEY");
                *seen_provider_request_inner
                    .lock()
                    .expect("mutex should lock") = Some(SeenProviderRequest {
                    body: payload,
                    authorization: header_string(&parts.headers, http::header::AUTHORIZATION),
                    accept_encoding: header_string(&parts.headers, http::header::ACCEPT_ENCODING),
                });

                let content = match provider_response {
                    "known" => format!(
                        "restored {} {} {}",
                        email_sentinels
                            .first()
                            .expect("user email sentinel should exist"),
                        access_token_sentinels
                            .first()
                            .expect("access token sentinel should exist"),
                        secret_key_sentinels
                            .first()
                            .expect("secret key sentinel should exist")
                    ),
                    "unknown" => "unknown <AETHER:EMAIL:TSRQPONMLKJIHGFEDCBA>".to_string(),
                    "pass_through" => "pass alice@example.com".to_string(),
                    _ => unreachable!("provider response mode should be known"),
                };

                Json(json!({
                    "id": format!("chatcmpl-{provider_response}"),
                    "object": "chat.completion",
                    "model": "gpt-5-upstream",
                    "choices": [{
                        "index": 0,
                        "message": {"role": "assistant", "content": content},
                        "finish_reason": "stop"
                    }],
                    "usage": {"prompt_tokens": 2, "completion_tokens": 3, "total_tokens": 5}
                }))
            }
        }),
    );
    let (provider_url, _provider_handle) = start_server(provider_app).await;
    let auth_repository = auth_repository_with_redaction_feature_settings(test_id, feature_enabled);
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            candidate_row(test_id),
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider(test_id, true)],
        vec![endpoint(test_id, provider_url)],
        vec![key(test_id)],
    ));
    let data_state = aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests(
        auth_repository,
        candidate_selection_repository,
        provider_catalog_repository,
        Arc::clone(&request_candidate_repository),
        DEV_ENCRYPTION_KEY,
    )
    .with_system_config_values_for_tests(system_config);
    let gateway_state = AppState::new()
        .expect("gateway state should build")
        .with_data_state_for_testkit(data_state);
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, _gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            format!("Bearer sk-client-{test_id}"),
        )
        .header(http::header::ACCEPT_ENCODING, "gzip")
        .header(TRACE_ID_HEADER, format!("trace-{test_id}"))
        .body(request_body.to_string())
        .send()
        .await
        .expect("request should succeed");

    let status = response.status();
    let execution_path = response
        .headers()
        .get(EXECUTION_PATH_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(ToOwned::to_owned);
    let response_text = response.text().await.expect("body should read");
    assert_eq!(status, StatusCode::OK, "{response_text}");
    assert_eq!(
        execution_path.as_deref(),
        Some(EXECUTION_PATH_EXECUTION_RUNTIME_SYNC)
    );
    let response_json: serde_json::Value =
        serde_json::from_str(&response_text).expect("response body should parse");

    let stored_candidates = request_candidate_repository
        .list_by_request_id(&format!("trace-{test_id}"))
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);

    let seen = seen_provider_request
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("provider request should be captured");

    (response_json, seen)
}

fn rich_pii_request() -> serde_json::Value {
    json!({
        "model": "gpt-5",
        "messages": [
            {"role": "system", "content": "Be concise."},
            {
                "role": "user",
                "content": [
                    {"type": "text", "text": "Contact alice@example.com now"},
                    {"type": "input_audio", "input_audio": {"data": "AAAA", "format": "wav"}}
                ]
            },
            {
                "role": "assistant",
                "content": "Preparing lookup.",
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {
                        "name": "lookup_contact",
                        "arguments": "{\"email\":\"bob@example.net\"}"
                    }
                }]
            },
            {
                "role": "tool",
                "tool_call_id": "call_1",
                "content": "Tool returned access_token=accessValueABCDEF1234567890abcdef secret_key=secretValueABCDEF1234567890abcdef"
            }
        ],
        "tools": [{
            "type": "function",
            "function": {
                "name": "lookup_contact",
                "parameters": {
                    "type": "object",
                    "properties": {"email": {"type": "string"}}
                }
            }
        }]
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ai_execute_sync_pii_redaction_round_trip() {
    ai_execute_sync_pii_redaction_round_trip_impl().await
}

async fn ai_execute_sync_pii_redaction_round_trip_impl() {
    let (response_json, seen) = run_sync_redaction_case(
        "ai-execute-sync-pii-redaction-round-trip",
        true,
        true,
        "known",
        rich_pii_request(),
    )
    .await;

    assert_eq!(seen.authorization, "Bearer sk-upstream-pii-redaction");
    assert_eq!(seen.accept_encoding, "identity");
    let provider_body_text = serde_json::to_string(&seen.body).expect("body should serialize");
    for original in [
        "alice@example.com",
        "bob@example.net",
        "access_token=accessValueABCDEF1234567890abcdef",
        "secret_key\\\":\\\"secretValueABCDEF1234567890abcdef",
    ] {
        assert!(
            !provider_body_text.contains(original),
            "leaked {original} in {provider_body_text}"
        );
    }
    assert!(provider_body_text.contains("<AETHER:EMAIL:"));
    assert!(provider_body_text.contains("<AETHER:ACCESS_TOKEN:"));
    assert!(provider_body_text.contains("<AETHER:SECRET_KEY:"));
    assert_eq!(seen.body["messages"][0]["role"], "system");
    assert_eq!(seen.body["messages"][1]["role"], "user");
    assert_eq!(seen.body["messages"][2]["role"], "assistant");
    assert_eq!(seen.body["messages"][3]["role"], "tool");

    let response_content = response_json["choices"][0]["message"]["content"]
        .as_str()
        .expect("assistant content should be text");
    assert!(response_content.contains("alice@example.com"));
    assert!(response_content.contains("access_token=accessValueABCDEF1234567890abcdef"));
    assert!(response_content.contains("secretValueABCDEF1234567890abcdef"));
    assert!(!response_content.contains("<AETHER:"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ai_execute_pii_redaction_disabled_module_passes_original_chat_through() {
    ai_execute_pii_redaction_disabled_module_passes_original_chat_through_impl().await
}

async fn ai_execute_pii_redaction_disabled_module_passes_original_chat_through_impl() {
    let (response_json, seen) = run_sync_redaction_case(
        "ai-execute-pii-redaction-disabled-module",
        false,
        true,
        "pass_through",
        rich_pii_request(),
    )
    .await;

    let provider_body_text = serde_json::to_string(&seen.body).expect("body should serialize");
    assert!(provider_body_text.contains("alice@example.com"));
    assert!(provider_body_text.contains("bob@example.net"));
    assert!(provider_body_text.contains("access_token=accessValueABCDEF1234567890abcdef"));
    assert!(provider_body_text.contains("secretValueABCDEF1234567890abcdef"));
    assert!(!provider_body_text.contains("<AETHER:"));
    assert_eq!(
        response_json["choices"][0]["message"]["content"],
        "pass alice@example.com"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ai_execute_pii_redaction_disabled_feature_passes_original_chat_through() {
    ai_execute_pii_redaction_disabled_feature_passes_original_chat_through_impl().await
}

async fn ai_execute_pii_redaction_disabled_feature_passes_original_chat_through_impl() {
    let (response_json, seen) = run_sync_redaction_case(
        "ai-execute-pii-redaction-disabled-provider",
        true,
        false,
        "pass_through",
        rich_pii_request(),
    )
    .await;

    let provider_body_text = serde_json::to_string(&seen.body).expect("body should serialize");
    assert!(provider_body_text.contains("alice@example.com"));
    assert!(provider_body_text.contains("bob@example.net"));
    assert!(provider_body_text.contains("access_token=accessValueABCDEF1234567890abcdef"));
    assert!(provider_body_text.contains("secretValueABCDEF1234567890abcdef"));
    assert!(!provider_body_text.contains("<AETHER:"));
    assert_eq!(
        response_json["choices"][0]["message"]["content"],
        "pass alice@example.com"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ai_execute_pii_redaction_empty_rules_passes_original_chat_through() {
    ai_execute_pii_redaction_empty_rules_passes_original_chat_through_impl().await
}

async fn ai_execute_pii_redaction_empty_rules_passes_original_chat_through_impl() {
    let (response_json, seen) = run_sync_redaction_case_with_system_config(
        "ai-execute-pii-redaction-empty-entities",
        true,
        "pass_through",
        rich_pii_request(),
        redaction_config_with_rules(true, json!([])),
    )
    .await;

    let provider_body_text = serde_json::to_string(&seen.body).expect("body should serialize");
    assert!(provider_body_text.contains("alice@example.com"));
    assert!(provider_body_text.contains("bob@example.net"));
    assert!(provider_body_text.contains("access_token=accessValueABCDEF1234567890abcdef"));
    assert!(provider_body_text.contains("secretValueABCDEF1234567890abcdef"));
    assert!(!provider_body_text.contains("<AETHER:"));
    assert_eq!(
        response_json["choices"][0]["message"]["content"],
        "pass alice@example.com"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ai_execute_pii_redaction_unknown_sentinel_like_output_is_not_restored() {
    ai_execute_pii_redaction_unknown_sentinel_like_output_is_not_restored_impl().await
}

async fn ai_execute_pii_redaction_unknown_sentinel_like_output_is_not_restored_impl() {
    let (response_json, seen) = run_sync_redaction_case(
        "ai-execute-pii-redaction-unknown-sentinel",
        true,
        true,
        "unknown",
        rich_pii_request(),
    )
    .await;

    let provider_body_text = serde_json::to_string(&seen.body).expect("body should serialize");
    assert!(!provider_body_text.contains("alice@example.com"));
    assert!(provider_body_text.contains("<AETHER:EMAIL:"));
    assert_eq!(
        response_json["choices"][0]["message"]["content"],
        "unknown <AETHER:EMAIL:TSRQPONMLKJIHGFEDCBA>"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ai_execute_pii_redaction_restores_executed_candidate_session_after_later_candidate_planning(
) {
    ai_execute_pii_redaction_restores_executed_candidate_session_after_later_candidate_planning_impl().await
}

async fn ai_execute_pii_redaction_restores_executed_candidate_session_after_later_candidate_planning_impl(
) {
    let seen_provider_request = Arc::new(Mutex::new(None::<SeenProviderRequest>));
    let seen_provider_request_clone = Arc::clone(&seen_provider_request);
    let provider_app = Router::new().route(
        "/chat/completions",
        any(move |request: Request| {
            let seen_provider_request_inner = Arc::clone(&seen_provider_request_clone);
            async move {
                let (parts, body) = request.into_parts();
                let raw_body = to_bytes(body, usize::MAX).await.expect("body should read");
                let payload: serde_json::Value =
                    serde_json::from_slice(&raw_body).expect("provider payload should parse");
                let payload_text = serde_json::to_string(&payload).expect("payload should serialize");
                let email_sentinel = collect_sentinels(&payload_text, "EMAIL")
                    .into_iter()
                    .next()
                    .expect("email sentinel should exist");
                *seen_provider_request_inner.lock().expect("mutex should lock") = Some(
                    SeenProviderRequest {
                        body: payload,
                        authorization: header_string(&parts.headers, http::header::AUTHORIZATION),
                        accept_encoding: header_string(&parts.headers, http::header::ACCEPT_ENCODING),
                    },
                );

                Json(json!({
                    "id": "chatcmpl-redaction-candidate-session",
                    "object": "chat.completion",
                    "model": "gpt-5-upstream",
                    "choices": [{
                        "index": 0,
                        "message": {"role": "assistant", "content": format!("restored {email_sentinel}")},
                        "finish_reason": "stop"
                    }],
                    "usage": {"prompt_tokens": 2, "completion_tokens": 3, "total_tokens": 5}
                }))
            }
        }),
    );
    let (provider_url, _provider_handle) = start_server(provider_app).await;
    let auth_repository =
        auth_repository_with_redaction_feature_settings("redaction-candidate-session", true);
    let mut later_candidate = candidate_row("redaction-candidate-session");
    later_candidate.provider_id = "provider-redaction-candidate-session-later".to_string();
    later_candidate.endpoint_id = "endpoint-redaction-candidate-session-later".to_string();
    later_candidate.key_id = "key-redaction-candidate-session-later".to_string();
    later_candidate.provider_priority = 20;
    later_candidate.key_internal_priority = 6;
    later_candidate.model_id = "model-redaction-candidate-session-later".to_string();
    later_candidate.global_model_id = "global-model-redaction-candidate-session-later".to_string();
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            candidate_row("redaction-candidate-session"),
            later_candidate,
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let mut later_provider = provider("redaction-candidate-session", false);
    later_provider.id = "provider-redaction-candidate-session-later".to_string();
    let mut later_endpoint = endpoint(
        "redaction-candidate-session",
        "http://127.0.0.1:9".to_string(),
    );
    later_endpoint.id = "endpoint-redaction-candidate-session-later".to_string();
    later_endpoint.provider_id = "provider-redaction-candidate-session-later".to_string();
    let mut later_key = key("redaction-candidate-session");
    later_key.id = "key-redaction-candidate-session-later".to_string();
    later_key.provider_id = "provider-redaction-candidate-session-later".to_string();
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![
            provider("redaction-candidate-session", true),
            later_provider,
        ],
        vec![
            endpoint("redaction-candidate-session", provider_url),
            later_endpoint,
        ],
        vec![key("redaction-candidate-session"), later_key],
    ));
    let data_state = aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests(
        auth_repository,
        candidate_selection_repository,
        provider_catalog_repository,
        Arc::clone(&request_candidate_repository),
        DEV_ENCRYPTION_KEY,
    )
    .with_system_config_values_for_tests(redaction_config(true));
    let gateway_state = AppState::new()
        .expect("gateway state should build")
        .with_data_state_for_testkit(data_state);
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, _gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-redaction-candidate-session",
        )
        .header(TRACE_ID_HEADER, "trace-redaction-candidate-session")
        .body(
            json!({
                "model": "gpt-5",
                "messages": [{"role": "user", "content": "Contact alice@example.com"}]
            })
            .to_string(),
        )
        .send()
        .await
        .expect("request should succeed");

    let status = response.status();
    let response_text = response.text().await.expect("body should read");
    assert_eq!(status, StatusCode::OK, "{response_text}");
    let response_json: serde_json::Value =
        serde_json::from_str(&response_text).expect("response body should parse");
    assert_eq!(
        response_json["choices"][0]["message"]["content"],
        "restored alice@example.com"
    );
    let seen = seen_provider_request
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("provider request should be captured");
    let provider_body_text = serde_json::to_string(&seen.body).expect("body should serialize");
    assert!(!provider_body_text.contains("alice@example.com"));
    assert!(provider_body_text.contains("<AETHER:EMAIL:"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pii_redaction_forwards_text_above_previous_scan_cap_only_after_masking() {
    pii_redaction_forwards_text_above_previous_scan_cap_only_after_masking_impl().await
}

async fn pii_redaction_forwards_text_above_previous_scan_cap_only_after_masking_impl() {
    let mut request = rich_pii_request();
    request["messages"]
        .as_array_mut()
        .expect("messages should be an array")
        .push(json!({
            "role": "user",
            "content": "x".repeat(2 * 1024 * 1024 + 1),
        }));

    let (response_json, seen) =
        run_sync_redaction_case("pii-redaction-large-request", true, true, "known", request).await;

    let provider_body_text = serde_json::to_string(&seen.body).expect("body should serialize");
    assert!(!provider_body_text.contains("alice@example.com"));
    assert!(provider_body_text.contains("<AETHER:EMAIL:"));
    assert_eq!(
        response_json["choices"][0]["message"]["content"],
        "restored alice@example.com access_token=accessValueABCDEF1234567890abcdef secret_key=secretValueABCDEF1234567890abcdef"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ai_execute_pii_redaction_missing_encryption_key_fails_closed_before_provider() {
    ai_execute_pii_redaction_missing_encryption_key_fails_closed_before_provider_impl().await
}

async fn ai_execute_pii_redaction_missing_encryption_key_fails_closed_before_provider_impl() {
    let execution_runtime_hits = Arc::new(AtomicUsize::new(0));
    let execution_runtime_hits_clone = Arc::clone(&execution_runtime_hits);
    let test_id = "ai-execute-pii-redaction-missing-encryption-key";
    let auth_repository = auth_repository_with_redaction_feature_settings(test_id, true);
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            candidate_row(test_id),
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider(test_id, true)],
        vec![endpoint(test_id, "https://example.com".to_string())],
        vec![{
            // This scenario is about the PII redaction key, not the upstream
            // credential; leave the latter unsealed so it cannot mask the
            // missing-key branch under test.
            let mut key = key(test_id);
            key.encrypted_api_key = None;
            key
        }],
    ));
    let data_state = aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests(
        auth_repository,
        candidate_selection_repository,
        provider_catalog_repository,
        Arc::clone(&request_candidate_repository),
        "",
    )
    .with_system_config_values_for_tests(redaction_config(true));
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_testkit(move |plan| {
            execution_runtime_hits_clone.fetch_add(1, Ordering::SeqCst);
            Ok(serde_json::from_value(json!({
                "request_id": plan.request_id.clone(),
                "status_code": 200,
                "headers": {"content-type": "application/json"},
                "body": {"json_body": {"ok": true}}
            }))
            .expect("scripted execution result should deserialize"))
        })
        .with_data_state_for_testkit(data_state);
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, _gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            format!("Bearer sk-client-{test_id}"),
        )
        .header(TRACE_ID_HEADER, format!("trace-{test_id}"))
        .body(rich_pii_request().to_string())
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let response_text = response.text().await.expect("body should read");
    for original in [
        "alice@example.com",
        "bob@example.net",
        "accessValueABCDEF1234567890abcdef",
        "secretValueABCDEF1234567890abcdef",
    ] {
        assert!(!response_text.contains(original));
    }
    assert!(!response_text.contains("<AETHER:"));
    assert_eq!(execution_runtime_hits.load(Ordering::SeqCst), 0);
}
