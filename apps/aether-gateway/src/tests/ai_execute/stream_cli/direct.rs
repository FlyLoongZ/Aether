use super::{
    any, build_router_with_state, build_state_with_execution_runtime_override, json,
    run_stream_cli_test, start_server, strip_sse_keepalive_comments, to_bytes, Arc, Body, Bytes,
    HeaderValue, Infallible, Json, Mutex, Request, Response, Router, StatusCode,
    UsageRuntimeConfig, TRACE_ID_HEADER,
};
use crate::tests::DEV_ENCRYPTION_KEY;
use crate::tests::{hash_api_key, seal_catalog_api_key, seal_catalog_auth_config};
use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow;
use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus,
};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::usage::UsageReadRepository;
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_data_memory::usage::InMemoryUsageReadRepository;

#[test]
fn gateway_executes_codex_cli_stream_via_local_decision_gate_after_oauth_refresh() {
    run_stream_cli_test(
        "gateway_executes_codex_cli_stream_via_local_decision_gate_after_oauth_refresh",
        gateway_executes_codex_cli_stream_via_local_decision_gate_after_oauth_refresh_impl,
    );
}

async fn gateway_executes_codex_cli_stream_via_local_decision_gate_after_oauth_refresh_impl() {
    #[derive(Debug, Clone)]
    struct SeenExecutionRuntimeStreamRequest {
        trace_id: String,
        url: String,
        model: String,
        service_tier: String,
        content_encoding: String,
        stream: bool,
        accept: String,
        authorization: String,
        chatgpt_account_id: String,
        fedramp: String,
        x_client_request_id: String,
        session_id: String,
        thread_id: String,
        prompt_cache_key: String,
        responses_lite: String,
        has_top_level_tools: bool,
        has_top_level_instructions: bool,
        has_additional_tools: bool,
        parallel_tool_calls: bool,
        reasoning_effort: String,
        reasoning_context: String,
        has_compaction_trigger: bool,
        has_context_management: bool,
    }

    #[derive(Debug, Clone)]
    struct SeenReportStreamRequest {}

    #[derive(Debug, Clone)]
    struct SeenRefreshRequest {
        content_type: String,
        body: String,
    }

    fn sample_auth_snapshot(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
        crate::tests::support::sample_auth_snapshot_with(
            api_key_id,
            user_id,
            "alice",
            "alice@example.com",
            serde_json::json!(["openai", "codex"]),
            serde_json::json!(["openai:responses"]),
            serde_json::json!(["gpt-5.6-sol"]),
        )
    }

    fn sample_candidate_row() -> StoredMinimalCandidateSelectionRow {
        crate::tests::support::minimal_candidate_row(&crate::tests::support::CandidateRowSpec {
            id_suffix: "codex-cli-stream-local-1",
            provider_name: "codex",
            provider_type: "codex",
            api_format: "openai:responses",
            api_family: "openai",
            endpoint_kind: Some("cli"),
            key_name: "oauth",
            key_auth_type: "oauth",
            global_model_name: "gpt-5.6-sol",
            upstream_model: "gpt-5.6-sol",
        })
    }

    fn sample_provider_catalog_provider() -> StoredProviderCatalogProvider {
        StoredProviderCatalogProvider::new(
            "provider-codex-cli-stream-local-1".to_string(),
            "codex".to_string(),
            Some("https://chatgpt.com".to_string()),
            "codex".to_string(),
        )
        .expect("provider should build")
        .with_transport_fields(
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

    fn sample_provider_catalog_endpoint() -> StoredProviderCatalogEndpoint {
        StoredProviderCatalogEndpoint::new(
            "endpoint-codex-cli-stream-local-1".to_string(),
            "provider-codex-cli-stream-local-1".to_string(),
            "openai:responses".to_string(),
            Some("openai".to_string()),
            Some("cli".to_string()),
            true,
        )
        .expect("endpoint should build")
        .with_transport_fields(
            "https://chatgpt.com/backend-api/codex".to_string(),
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

    fn sample_provider_catalog_key() -> StoredProviderCatalogKey {
        let encrypted_auth_config = seal_catalog_auth_config(
            "provider-codex-cli-stream-local-1",
            "key-codex-cli-stream-local-1",
            r#"{"provider_type":"codex","refresh_token":"rt-codex-stream-local-123","account_id":"acc-codex-stream-local-123","is_fedramp":true}"#,
        );
        StoredProviderCatalogKey::new(
            "key-codex-cli-stream-local-1".to_string(),
            "provider-codex-cli-stream-local-1".to_string(),
            "oauth".to_string(),
            "oauth".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_transport_fields(
            Some(serde_json::json!(["openai:responses"])),
            seal_catalog_api_key(
                "provider-codex-cli-stream-local-1",
                "key-codex-cli-stream-local-1",
                "__placeholder__",
            ),
            Some(encrypted_auth_config),
            None,
            Some(serde_json::json!({"openai:responses": 1})),
            None,
            None,
            None,
            None,
        )
        .expect("key transport should build")
    }

    let seen_execution_runtime = Arc::new(Mutex::new(None::<SeenExecutionRuntimeStreamRequest>));
    let seen_execution_runtime_clone = Arc::clone(&seen_execution_runtime);
    let seen_report = Arc::new(Mutex::new(None::<SeenReportStreamRequest>));
    let seen_report_clone = Arc::clone(&seen_report);
    let seen_refresh = Arc::new(Mutex::new(None::<SeenRefreshRequest>));
    let seen_refresh_clone = Arc::clone(&seen_refresh);
    let decision_hits = Arc::new(Mutex::new(0usize));
    let decision_hits_clone = Arc::clone(&decision_hits);
    let plan_hits = Arc::new(Mutex::new(0usize));
    let plan_hits_clone = Arc::clone(&plan_hits);
    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new()
        .route(
            "/api/internal/gateway/resolve",
            any(|_request: Request| async move {
                Json(json!({
                    "action": "proxy_public",
                    "route_class": "ai_public",
                    "route_family": "openai",
                    "route_kind": "cli",
                    "auth_endpoint_signature": "openai:responses",
                    "execution_runtime_candidate": true,
                    "auth_context": {
                        "user_id": "user-codex-cli-stream-local-123",
                        "api_key_id": "key-codex-cli-stream-local-123",
                        "access_allowed": true
                    },
                    "public_path": "/v1/responses"
                }))
            }),
        )
        .route(
            "/api/internal/gateway/decision-stream",
            any(move |_request: Request| {
                let decision_hits_inner = Arc::clone(&decision_hits_clone);
                async move {
                    *decision_hits_inner.lock().expect("mutex should lock") += 1;
                    Json(json!({"action": "proxy_public"}))
                }
            }),
        )
        .route(
            "/api/internal/gateway/plan-stream",
            any(move |_request: Request| {
                let plan_hits_inner = Arc::clone(&plan_hits_clone);
                async move {
                    *plan_hits_inner.lock().expect("mutex should lock") += 1;
                    Json(json!({"action": "proxy_public"}))
                }
            }),
        )
        .route(
            "/api/internal/gateway/report-stream",
            any(move |request: Request| {
                let seen_report_inner = Arc::clone(&seen_report_clone);
                async move {
                    let (_parts, body) = request.into_parts();
                    let _ = to_bytes(body, usize::MAX).await.expect("body should read");
                    *seen_report_inner.lock().expect("mutex should lock") =
                        Some(SeenReportStreamRequest {});
                    Json(json!({"ok": true}))
                }
            }),
        )
        .route(
            "/v1/responses",
            any(move |_request: Request| {
                let public_hits_inner = Arc::clone(&public_hits_clone);
                async move {
                    *public_hits_inner.lock().expect("mutex should lock") += 1;
                    let stream = futures_util::stream::iter([Ok::<_, Infallible>(
                        Bytes::from_static(b"unexpected"),
                    )]);
                    let mut response = Response::builder()
                        .status(StatusCode::OK)
                        .body(Body::from_stream(stream))
                        .expect("response should build");
                    response.headers_mut().insert(
                        http::header::CONTENT_TYPE,
                        HeaderValue::from_static("text/plain"),
                    );
                    response
                }
            }),
        );

    let refresh = Router::new().route(
        "/oauth/token",
        any(move |request: Request| {
            let seen_refresh_inner = Arc::clone(&seen_refresh_clone);
            async move {
                let (parts, body) = request.into_parts();
                let raw_body = to_bytes(body, usize::MAX).await.expect("body should read");
                *seen_refresh_inner.lock().expect("mutex should lock") = Some(SeenRefreshRequest {
                    content_type: crate::tests::support::header_string(
                        &parts.headers,
                        http::header::CONTENT_TYPE,
                    ),
                    body: String::from_utf8(raw_body.to_vec())
                        .expect("refresh body should be utf8"),
                });
                Json(json!({
                    "access_token": "refreshed-codex-stream-access-token",
                    "refresh_token": "rt-codex-stream-local-456",
                    "token_type": "Bearer",
                    "expires_in": 3600
                }))
            }
        }),
    );

    let execution_runtime = Router::new().route(
        "/v1/execute/stream",
        any(move |request: Request| {
            let seen_execution_runtime_inner = Arc::clone(&seen_execution_runtime_clone);
            async move {
                let (parts, body) = request.into_parts();
                let raw_body = to_bytes(body, usize::MAX).await.expect("body should read");
                let payload: serde_json::Value =
                    serde_json::from_slice(&raw_body).expect("execution runtime payload should parse");
                *seen_execution_runtime_inner.lock().expect("mutex should lock") =
                    Some(SeenExecutionRuntimeStreamRequest {
                        trace_id: crate::tests::support::header_string(&parts.headers, TRACE_ID_HEADER),
                        url: crate::tests::support::payload_string(&payload, &["url"]),
                        model: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .and_then(|value| value.get("model"))
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        service_tier: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .and_then(|value| value.get("service_tier"))
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        content_encoding: crate::tests::support::payload_string(&payload, &["content_encoding"]),
                        stream: payload
                            .get("stream")
                            .and_then(|value| value.as_bool())
                            .unwrap_or(false),
                        accept: crate::tests::support::payload_string(&payload, &["headers", "accept"]),
                        authorization: crate::tests::support::payload_string(&payload, &["headers", "authorization"]),
                        chatgpt_account_id: crate::tests::support::payload_string(&payload, &["headers", "chatgpt-account-id"]),
                        fedramp: crate::tests::support::payload_string(&payload, &["headers", "x-openai-fedramp"]),
                        x_client_request_id: crate::tests::support::payload_string(&payload, &["headers", "x-client-request-id"]),
                        session_id: crate::tests::support::payload_string(&payload, &["headers", "session-id"]),
                        thread_id: crate::tests::support::payload_string(&payload, &["headers", "thread-id"]),
                        prompt_cache_key: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .and_then(|value| value.get("prompt_cache_key"))
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        responses_lite: payload
                            .get("headers")
                            .and_then(|value| {
                                value.get("x-openai-internal-codex-responses-lite")
                            })
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        has_top_level_tools: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .is_some_and(|body| body.get("tools").is_some()),
                        has_top_level_instructions: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .is_some_and(|body| body.get("instructions").is_some()),
                        has_additional_tools: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .and_then(|value| value.get("input"))
                            .and_then(|value| value.as_array())
                            .and_then(|input| input.first())
                            .and_then(|item| item.get("type"))
                            .and_then(|value| value.as_str())
                            == Some("additional_tools"),
                        parallel_tool_calls: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .and_then(|value| value.get("parallel_tool_calls"))
                            .and_then(|value| value.as_bool())
                            .unwrap_or(true),
                        reasoning_effort: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .and_then(|value| value.get("reasoning"))
                            .and_then(|value| value.get("effort"))
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        reasoning_context: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .and_then(|value| value.get("reasoning"))
                            .and_then(|value| value.get("context"))
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        has_compaction_trigger: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .and_then(|value| value.get("input"))
                            .and_then(|value| value.as_array())
                            .is_some_and(|input| {
                                input.iter().any(|item| {
                                    item.get("type").and_then(|value| value.as_str())
                                        == Some("compaction_trigger")
                                })
                            }),
                        has_context_management: payload
                            .get("body")
                            .and_then(|value| value.get("json_body"))
                            .is_some_and(|body| body.get("context_management").is_some()),
                    });
                let frames = async_stream::stream! {
                    yield Ok::<Bytes, Infallible>(Bytes::from_static(
                        b"{\"type\":\"headers\",\"payload\":{\"kind\":\"headers\",\"status_code\":200,\"headers\":{\"content-type\":\"application/octet-stream\"}}}\n",
                    ));
                    yield Ok::<Bytes, Infallible>(Bytes::from_static(
                        b"{\"type\":\"data\",\"payload\":{\"kind\":\"data\",\"text\":\"event: response.output_item.done\\ndata: {\\\"type\\\":\\\"response.output_item.done\\\",\\\"item\\\":{\\\"type\\\":\\\"compaction\\\",\\\"encrypted_content\\\":\\\"ENCRYPTED_CONTEXT_COMPACTION_SUMMARY\\\"}}\\n\\n\"}}\n",
                    ));
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    yield Ok::<Bytes, Infallible>(Bytes::from_static(
                        b"{\"type\":\"data\",\"payload\":{\"kind\":\"data\",\"text\":\"event: response.completed\\ndata: {\\\"type\\\":\\\"response.completed\\\",\\\"response\\\":{\\\"id\\\":\\\"resp_codex_cli_stream_local_123\\\",\\\"object\\\":\\\"response\\\",\\\"model\\\":\\\"gpt-5.6-sol\\\",\\\"status\\\":\\\"completed\\\",\\\"usage\\\":{\\\"input_tokens\\\":1,\\\"output_tokens\\\":2,\\\"total_tokens\\\":3}}}\\n\\n\"}}\n",
                    ));
                    yield Ok::<Bytes, Infallible>(Bytes::from_static(
                        b"{\"type\":\"telemetry\",\"payload\":{\"kind\":\"telemetry\",\"telemetry\":{\"elapsed_ms\":41}}}\n",
                    ));
                    yield Ok::<Bytes, Infallible>(Bytes::from_static(
                        b"{\"type\":\"eof\",\"payload\":{\"kind\":\"eof\"}}\n",
                    ));
                };
                let mut response = Response::builder()
                    .status(StatusCode::OK)
                    .body(Body::from_stream(frames))
                    .expect("response should build");
                response.headers_mut().insert(
                    http::header::CONTENT_TYPE,
                    HeaderValue::from_static("application/x-ndjson"),
                );
                response
            }
        }),
    );

    let client_api_key = "sk-client-codex-cli-stream-local";
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key(client_api_key)),
        sample_auth_snapshot(
            "key-codex-cli-stream-local-123",
            "user-codex-cli-stream-local-123",
        ),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_candidate_row(),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![sample_provider_catalog_provider()],
        vec![sample_provider_catalog_endpoint()],
        vec![sample_provider_catalog_key()],
    ));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let (refresh_url, refresh_handle) = start_server(refresh).await;
    let (execution_runtime_url, execution_runtime_handle) = start_server(execution_runtime).await;
    let oauth_refresh =
        aether_provider_transport::LocalOAuthRefreshCoordinator::with_adapters_for_tests(vec![
            Arc::new(
                aether_provider_transport::oauth_refresh::GenericOAuthRefreshAdapter::default()
                    .with_token_url_for_tests("codex", format!("{refresh_url}/oauth/token")),
            ),
        ]);
    let gateway_state = build_state_with_execution_runtime_override(execution_runtime_url.clone())
    .with_data_state_for_tests(
        aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
            auth_repository,
            candidate_selection_repository,
            provider_catalog_repository,
            Arc::clone(&request_candidate_repository),
            Arc::clone(&usage_repository),
            DEV_ENCRYPTION_KEY,
        )
        .with_system_config_values_for_tests([(
            "request_record_level".to_string(),
            json!("base"),
        )]),
    )
    .with_oauth_refresh_coordinator_for_tests(oauth_refresh)
    .with_usage_runtime_for_tests(UsageRuntimeConfig {
        enabled: true,
        ..UsageRuntimeConfig::default()
    });
    let gateway = build_router_with_state(gateway_state)
        .layer(tower_http::compression::CompressionLayer::new());
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let mut response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/responses"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(http::header::ACCEPT_ENCODING, "gzip")
        .header(
            http::header::AUTHORIZATION,
            format!("Bearer {client_api_key}"),
        )
        .header("session-id", "session-codex-stream-local-123")
        .header("thread-id", "thread-codex-stream-local-123")
        .header(
            "x-client-request-id",
            "thread-codex-stream-local-123",
        )
        .header(TRACE_ID_HEADER, "trace-codex-cli-stream-local-123")
        .body(
            r#"{"model":"gpt-5.6-sol","service_tier":"ultrafast","instructions":"Use the configured tools.","input":[{"type":"message","role":"user","content":[{"type":"input_text","text":"compact"}]},{"type":"compaction_trigger"}],"tools":[{"type":"function","name":"lookup","parameters":{"type":"object"}}],"context_management":[{"type":"compaction","compact_threshold":128000}],"parallel_tool_calls":true,"prompt_cache_key":"thread-codex-stream-local-123","client_metadata":{"session_id":"session-codex-stream-local-123","thread_id":"thread-codex-stream-local-123"},"stream":true}"#,
        )
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(http::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("text/event-stream")
    );
    assert!(
        response
            .headers()
            .get(http::header::CONTENT_ENCODING)
            .is_none(),
        "SSE responses must not be gzip-buffered"
    );
    let first_event = tokio::time::timeout(
        std::time::Duration::from_millis(100),
        super::super::next_non_keepalive_chunk(&mut response),
    )
    .await
    .expect("first upstream SSE event should reach the client before completion");
    assert!(
        first_event.starts_with(b"event: response.output_item.done\n"),
        "unexpected first event: {}",
        String::from_utf8_lossy(&first_event)
    );
    let response_body =
        strip_sse_keepalive_comments(&response.text().await.expect("body should read"));
    let response_body = format!("{}{}", String::from_utf8_lossy(&first_event), response_body);
    assert!(response_body.contains("event: response.output_item.done\n"));
    assert!(response_body.contains("\"type\":\"compaction\""));
    assert!(response_body.contains("ENCRYPTED_CONTEXT_COMPACTION_SUMMARY"));
    let data_line = response_body
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .find(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .and_then(|event| event.get("type").cloned())
                .and_then(|value| value.as_str().map(ToOwned::to_owned))
                .as_deref()
                == Some("response.completed")
        })
        .expect("completed event data should exist");
    let completed_event: serde_json::Value =
        serde_json::from_str(data_line).expect("completed event should parse");
    let created_at = completed_event["response"]["created_at"]
        .as_i64()
        .expect("created_at should be a unix timestamp");

    assert_eq!(
        completed_event,
        json!({
            "type": "response.completed",
            "response": {
                "id": "resp_codex_cli_stream_local_123",
                "object": "response",
                "model": "gpt-5.6-sol",
                "status": "completed",
                "usage": {
                    "input_tokens": 1,
                    "output_tokens": 2,
                    "total_tokens": 3
                },
                "output": [],
                "created_at": created_at,
                "completed_at": created_at,
                "output_text": ""
            }
        })
    );

    let seen_refresh_request = seen_refresh
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("refresh request should be captured");
    assert_eq!(
        seen_refresh_request.content_type,
        "application/x-www-form-urlencoded"
    );
    assert!(seen_refresh_request
        .body
        .contains("grant_type=refresh_token"));
    assert!(seen_refresh_request
        .body
        .contains("client_id=app_EMoamEEZ73f0CkXaXp7hrann"));
    assert!(seen_refresh_request
        .body
        .contains("refresh_token=rt-codex-stream-local-123"));

    let seen_execution_runtime_request = seen_execution_runtime
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("execution runtime stream should be captured");
    assert_eq!(
        seen_execution_runtime_request.trace_id,
        "trace-codex-cli-stream-local-123"
    );
    assert_eq!(
        seen_execution_runtime_request.url,
        "https://chatgpt.com/backend-api/codex/responses"
    );
    assert_eq!(seen_execution_runtime_request.model, "gpt-5.6-sol");
    assert_eq!(seen_execution_runtime_request.service_tier, "ultrafast");
    assert_eq!(seen_execution_runtime_request.content_encoding, "zstd");
    assert!(seen_execution_runtime_request.stream);
    assert_eq!(seen_execution_runtime_request.accept, "text/event-stream");
    assert_eq!(
        seen_execution_runtime_request.authorization,
        "Bearer refreshed-codex-stream-access-token"
    );
    assert_eq!(
        seen_execution_runtime_request.chatgpt_account_id,
        "acc-codex-stream-local-123"
    );
    assert_eq!(seen_execution_runtime_request.fedramp, "true");
    assert_eq!(
        seen_execution_runtime_request.x_client_request_id,
        "thread-codex-stream-local-123"
    );
    assert_eq!(
        seen_execution_runtime_request.session_id,
        "session-codex-stream-local-123"
    );
    assert_eq!(
        seen_execution_runtime_request.thread_id,
        "thread-codex-stream-local-123"
    );
    assert_eq!(
        seen_execution_runtime_request.thread_id,
        seen_execution_runtime_request.prompt_cache_key
    );
    assert!(seen_execution_runtime_request.responses_lite.is_empty());
    assert!(seen_execution_runtime_request.has_top_level_tools);
    assert!(seen_execution_runtime_request.has_top_level_instructions);
    assert!(!seen_execution_runtime_request.has_additional_tools);
    assert!(seen_execution_runtime_request.parallel_tool_calls);
    assert_eq!(seen_execution_runtime_request.reasoning_effort, "low");
    assert!(seen_execution_runtime_request.reasoning_context.is_empty());
    assert!(seen_execution_runtime_request.has_compaction_trigger);
    assert!(seen_execution_runtime_request.has_context_management);

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-codex-cli-stream-local-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);

    let mut stored_usage;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        stored_usage = usage_repository
            .find_by_request_id("trace-codex-cli-stream-local-123")
            .await
            .expect("usage lookup should succeed");
        if stored_usage
            .as_ref()
            .is_some_and(|usage| usage.status == "completed")
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "usage should reach completed status"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let stored_usage = stored_usage.expect("usage should be recorded");
    assert_eq!(stored_usage.input_tokens, 1);
    assert_eq!(stored_usage.output_tokens, 2);
    assert_eq!(stored_usage.total_tokens, 3);
    assert!(!stored_usage
        .request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert!(!stored_usage
        .provider_request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert!(!stored_usage
        .response_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert!(!stored_usage
        .client_response_body
        .as_ref()
        .is_some_and(|body| body.is_present()));

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(
        seen_report.lock().expect("mutex should lock").is_none(),
        "report-stream should stay local when request candidate persistence is available"
    );

    assert_eq!(*decision_hits.lock().expect("mutex should lock"), 0);
    assert_eq!(*plan_hits.lock().expect("mutex should lock"), 0);
    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    execution_runtime_handle.abort();
    refresh_handle.abort();
    upstream_handle.abort();
}
