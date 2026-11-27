use std::convert::Infallible;

use axum::body::Bytes;

use super::{
    any, build_router_with_state, run_stream_provider_gemini_test, start_server,
    strip_sse_keepalive_comments, Arc, Body, HeaderValue, InMemoryAuthApiKeySnapshotRepository,
    InMemoryMinimalCandidateSelectionReadRepository, InMemoryProviderCatalogReadRepository,
    InMemoryRequestCandidateRepository, Mutex, Request, RequestCandidateReadRepository,
    RequestCandidateStatus, Response, Router, StatusCode, StoredAuthApiKeySnapshot,
    StoredMinimalCandidateSelectionRow, StoredProviderCatalogEndpoint, StoredProviderCatalogKey,
    StoredProviderCatalogProvider, TRACE_ID_HEADER,
};
use crate::tests::DEV_ENCRYPTION_KEY;
use crate::tests::{hash_api_key, seal_catalog_api_key};

#[test]
fn gateway_executes_gemini_chat_stream_via_local_decision_gate_with_local_stream_decision() {
    run_stream_provider_gemini_test(
        "gateway_executes_gemini_chat_stream_via_local_decision_gate_with_local_stream_decision",
        gateway_executes_gemini_chat_stream_via_local_decision_gate_with_local_stream_decision_impl,
    );
}

async fn gateway_executes_gemini_chat_stream_via_local_decision_gate_with_local_stream_decision_impl(
) {
    #[derive(Debug, Clone)]
    struct SeenExecutionRuntimeStreamRequest {
        trace_id: String,
        url: String,
        has_model_field: bool,
        accept: String,
        auth_header_value: String,
        exact_temperature: f64,
        endpoint_tag: String,
        metadata_mode: String,
        metadata_source: String,
        tool_config_present: bool,
        proxy_node_id: String,
        transport_profile_id: String,
    }

    fn sample_auth_snapshot(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
        crate::tests::support::sample_auth_snapshot_with(
            api_key_id,
            user_id,
            "alice",
            "alice@example.com",
            serde_json::json!(["gemini"]),
            serde_json::json!(["gemini:generate_content"]),
            serde_json::json!(["gemini-2.5-pro"]),
        )
    }

    fn sample_candidate_row() -> StoredMinimalCandidateSelectionRow {
        crate::tests::support::minimal_candidate_row(&crate::tests::support::CandidateRowSpec {
            id_suffix: "gemini-chat-local-stream-1",
            provider_name: "gemini",
            provider_type: "custom",
            api_format: "gemini:generate_content",
            api_family: "gemini",
            endpoint_kind: Some("chat"),
            key_name: "prod",
            key_auth_type: "api_key",
            global_model_name: "gemini-2.5-pro",
            upstream_model: "gemini-2.5-pro-upstream",
        })
    }

    fn sample_provider_catalog_provider() -> StoredProviderCatalogProvider {
        StoredProviderCatalogProvider::new(
            "provider-gemini-chat-local-stream-1".to_string(),
            "gemini".to_string(),
            Some("https://example.com".to_string()),
            "custom".to_string(),
        )
        .expect("provider should build")
        .with_transport_fields(
            true,
            false,
            false,
            None,
            Some(2),
            Some(serde_json::json!({"url":"http://provider-proxy.internal:8080"})),
            Some(20.0),
            None,
            None,
        )
    }

    fn sample_provider_catalog_endpoint() -> StoredProviderCatalogEndpoint {
        StoredProviderCatalogEndpoint::new(
            "endpoint-gemini-chat-local-stream-1".to_string(),
            "provider-gemini-chat-local-stream-1".to_string(),
            "gemini:generate_content".to_string(),
            Some("gemini".to_string()),
            Some("chat".to_string()),
            true,
        )
        .expect("endpoint should build")
        .with_transport_fields(
            "https://generativelanguage.googleapis.com".to_string(),
            Some(serde_json::json!([
                {"action":"set","key":"x-endpoint-tag","value":"gemini-chat-local-stream"}
            ])),
            Some(serde_json::json!([
                {"action":"set","path":"metadata.mode","value":"safe"},
                {"action":"rename","from":"metadata.client","to":"metadata.source"},
                {"action":"drop","path":"toolConfig"}
            ])),
            Some(2),
            None,
            None,
            None,
            None,
        )
        .expect("endpoint transport should build")
    }

    fn sample_provider_catalog_key() -> StoredProviderCatalogKey {
        StoredProviderCatalogKey::new(
            "key-gemini-chat-local-stream-1".to_string(),
            "provider-gemini-chat-local-stream-1".to_string(),
            "prod".to_string(),
            "api_key".to_string(),
            None,
            true,
        )
        .expect("key should build")
        .with_transport_fields(
            Some(serde_json::json!(["gemini:generate_content"])),
            seal_catalog_api_key(
                "provider-gemini-chat-local-stream-1",
                "key-gemini-chat-local-stream-1",
                "sk-upstream-gemini-chat-stream",
            ),
            None,
            None,
            Some(serde_json::json!({"gemini:generate_content": 1})),
            None,
            None,
            Some(serde_json::json!({"enabled": true, "node_id":"proxy-node-gemini-chat-stream"})),
            Some(serde_json::json!({"transport_profile":"chrome_136"})),
        )
        .expect("key transport should build")
    }

    let seen_execution_runtime = Arc::new(Mutex::new(None::<SeenExecutionRuntimeStreamRequest>));
    let seen_execution_runtime_clone = Arc::clone(&seen_execution_runtime);

    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());

    let upstream = Router::new().route(
        "/v1beta/models/gemini-2.5-pro:streamGenerateContent",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("client-gemini-chat-local-stream-key")),
        sample_auth_snapshot(
            "api-key-gemini-chat-local-stream-1",
            "user-gemini-chat-local-stream-1",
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

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway_state = crate::AppState::new()
    .expect("gateway should build")
    .with_execution_runtime_stream_override_for_tests(move |request| {
        let json_body = request.plan.body.json_body.as_ref();
        *seen_execution_runtime_clone.lock().expect("mutex should lock") =
            Some(SeenExecutionRuntimeStreamRequest {
                trace_id: request.trace_id.to_string(),
                url: request.plan.url.clone(),
                has_model_field: json_body
                    .and_then(|body| body.get("model"))
                    .is_some(),
                accept: request
                    .plan
                    .headers
                    .get("accept")
                    .cloned()
                    .unwrap_or_default(),
                auth_header_value: request
                    .plan
                    .headers
                    .get("x-goog-api-key")
                    .cloned()
                    .unwrap_or_default(),
                exact_temperature: json_body
                    .and_then(|body| body.get("generationConfig"))
                    .and_then(|value| value.get("temperature"))
                    .and_then(|value| value.as_f64())
                    .unwrap_or_default(),
                endpoint_tag: request
                    .plan
                    .headers
                    .get("x-endpoint-tag")
                    .cloned()
                    .unwrap_or_default(),
                metadata_mode: json_body
                    .and_then(|body| body.get("metadata"))
                    .and_then(|value| value.get("mode"))
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string(),
                metadata_source: json_body
                    .and_then(|body| body.get("metadata"))
                    .and_then(|value| value.get("source"))
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string(),
                tool_config_present: json_body
                    .and_then(|body| body.get("toolConfig"))
                    .is_some(),
                proxy_node_id: request
                    .plan
                    .proxy
                    .as_ref()
                    .and_then(|proxy| proxy.node_id.clone())
                    .unwrap_or_default(),
                transport_profile_id: request
                    .plan
                    .transport_profile
                    .as_ref()
                    .map(|profile| profile.profile_id.clone())
                    .unwrap_or_default(),
            });
        let frames = [
            "{\"type\":\"headers\",\"payload\":{\"kind\":\"headers\",\"status_code\":200,\"headers\":{\"content-type\":\"text/event-stream\"}}}\n",
            "{\"type\":\"data\",\"payload\":{\"kind\":\"data\",\"text\":\"data: {\\\"candidates\\\":[{\\\"content\\\":{\\\"parts\\\":[{\\\"text\\\":\\\"ok\\\"}]},\\\"finishReason\\\":\\\"STOP\\\"}]}\\n\\n\"}}\n",
            "{\"type\":\"telemetry\",\"payload\":{\"kind\":\"telemetry\",\"telemetry\":{\"elapsed_ms\":33,\"upstream_bytes\":26}}}\n",
            "{\"type\":\"eof\",\"payload\":{\"kind\":\"eof\"}}\n",
        ];
        let body = frames.into_iter().map(|line| {
            Ok::<_, Infallible>(Bytes::from_static(line.as_bytes()))
        });
        let mut response = Response::builder()
            .status(StatusCode::OK)
            .body(Body::from_stream(futures_util::stream::iter(body)))
            .expect("response should build");
        response.headers_mut().insert(
            http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-ndjson"),
        );
        Some(Ok(Some(response)))
    })
    .with_data_state_for_tests(
        aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests(
            auth_repository,
            candidate_selection_repository,
            provider_catalog_repository,
            Arc::clone(&request_candidate_repository),
            DEV_ENCRYPTION_KEY,
        )
        .attach_proxy_node_repository_for_tests(
            crate::tests::ai_execute::ai_execute_proxy_node_repository([
                "proxy-node-gemini-chat-stream",
            ]),
        ),
    );
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!(
            "{gateway_url}/v1beta/models/gemini-2.5-pro:streamGenerateContent?key=client-gemini-chat-local-stream-key"
        ))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(TRACE_ID_HEADER, "trace-gemini-chat-local-stream-1")
        .body(
            "{\"contents\":[],\"generationConfig\":{\"temperature\":0.2},\"metadata\":{\"client\":\"desktop-gemini-stream\"},\"toolConfig\":{\"functionCallingConfig\":{\"mode\":\"AUTO\"}}}",
        )
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        strip_sse_keepalive_comments(&response.text().await.expect("body should read")),
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"ok\"}]},\"finishReason\":\"STOP\"}]}\n\n"
    );

    let seen_execution_runtime_request = seen_execution_runtime
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("execution runtime stream should be captured");
    assert_eq!(
        seen_execution_runtime_request.trace_id,
        "trace-gemini-chat-local-stream-1"
    );
    assert_eq!(
        seen_execution_runtime_request.url,
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro-upstream:streamGenerateContent?alt=sse"
    );
    assert!(!seen_execution_runtime_request.has_model_field);
    assert_eq!(seen_execution_runtime_request.accept, "text/event-stream");
    assert_eq!(
        seen_execution_runtime_request.auth_header_value,
        "sk-upstream-gemini-chat-stream"
    );
    assert!((seen_execution_runtime_request.exact_temperature - 0.2).abs() < f64::EPSILON);
    assert_eq!(
        seen_execution_runtime_request.endpoint_tag,
        "gemini-chat-local-stream"
    );
    assert_eq!(seen_execution_runtime_request.metadata_mode, "safe");
    assert_eq!(
        seen_execution_runtime_request.metadata_source,
        "desktop-gemini-stream"
    );
    assert!(!seen_execution_runtime_request.tool_config_present);
    assert_eq!(
        seen_execution_runtime_request.proxy_node_id,
        "proxy-node-gemini-chat-stream"
    );
    assert_eq!(
        seen_execution_runtime_request.transport_profile_id,
        "chrome_136"
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-gemini-chat-local-stream-1")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}
