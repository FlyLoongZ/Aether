use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};

use super::{
    any, build_router_with_state, hash_api_key, json, sample_auth_snapshot,
    sample_files_candidate_row, sample_files_provider_catalog_endpoint,
    sample_files_provider_catalog_key, sample_files_provider_catalog_provider,
    sample_files_proxy_node_repository, start_server, AppState, Arc, Body,
    InMemoryAuthApiKeySnapshotRepository, InMemoryMinimalCandidateSelectionReadRepository,
    InMemoryProviderCatalogReadRepository, InMemoryRequestCandidateRepository, Mutex, Request,
    RequestCandidateReadRepository, RequestCandidateStatus, Router, StatusCode, TRACE_ID_HEADER,
};
use crate::tests::DEV_ENCRYPTION_KEY;

#[test]
fn gateway_executes_gemini_files_upload_via_local_decision_gate_with_local_planning_only() {
    super::run_files_test(
        "gateway_executes_gemini_files_upload_via_local_decision_gate_with_local_planning_only",
        gateway_executes_gemini_files_upload_via_local_decision_gate_with_local_planning_only_impl,
    );
}

async fn gateway_executes_gemini_files_upload_via_local_decision_gate_with_local_planning_only_impl(
) {
    #[derive(Debug, Clone)]
    struct SeenExecutionRuntimeSyncRequest {
        method: String,
        url: String,
        auth_header_value: String,
        content_type: String,
        body_bytes_b64: String,
        endpoint_tag: String,
        proxy_node_id: String,
        transport_profile_id: String,
    }

    let seen_execution_runtime = Arc::new(Mutex::new(None::<SeenExecutionRuntimeSyncRequest>));
    let seen_execution_runtime_clone = Arc::clone(&seen_execution_runtime);

    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new().route(
        "/upload/v1beta/files",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("client-files-upload-local-key")),
        sample_auth_snapshot("key-files-upload-local-123", "user-files-upload-local-123"),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_files_candidate_row(),
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let mut provider = sample_files_provider_catalog_provider();
    provider.proxy = Some(serde_json::json!({"url":"http://provider-proxy.internal:8080"}));
    let mut endpoint = sample_files_provider_catalog_endpoint();
    endpoint.custom_path = Some("/custom/upload/v1beta/files".to_string());
    endpoint.header_rules = Some(
        serde_json::json!([{"action":"set","key":"x-endpoint-tag","value":"gemini-files-upload-local"}]),
    );
    let mut key = sample_files_provider_catalog_key();
    key.proxy = Some(
        serde_json::json!({"enabled": true, "node_id":"proxy-node-gemini-files-upload-local"}),
    );
    key.fingerprint = Some(serde_json::json!({"transport_profile":"chrome_136"}));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        vec![endpoint],
        vec![key],
    ));

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_tests(move |plan| {
            *seen_execution_runtime_clone
                .lock()
                .expect("mutex should lock") = Some(SeenExecutionRuntimeSyncRequest {
                method: plan.method.clone(),
                url: plan.url.clone(),
                auth_header_value: plan
                    .headers
                    .get("x-goog-api-key")
                    .cloned()
                    .unwrap_or_default(),
                content_type: plan
                    .headers
                    .get("content-type")
                    .cloned()
                    .unwrap_or_default(),
                body_bytes_b64: plan.body.body_bytes_b64.clone().unwrap_or_default(),
                endpoint_tag: plan
                    .headers
                    .get("x-endpoint-tag")
                    .cloned()
                    .unwrap_or_default(),
                proxy_node_id: plan
                    .proxy
                    .as_ref()
                    .and_then(|proxy| proxy.node_id.clone())
                    .unwrap_or_default(),
                transport_profile_id: plan
                    .transport_profile
                    .as_ref()
                    .map(|profile| profile.profile_id.clone())
                    .unwrap_or_default(),
            });
            serde_json::from_value(json!({
                "request_id": "trace-gemini-files-upload-local-123",
                "status_code": 200,
                "headers": {
                    "content-type": "application/json"
                },
                "body": {
                    "json_body": {
                        "file": {
                            "name": "files/uploaded-local-123"
                        }
                    }
                },
                "telemetry": {
                    "elapsed_ms": 19
                }
            }))
            .map_err(|error| crate::GatewayError::Internal(error.to_string()))
        })
        .with_data_state_for_tests(
            aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                DEV_ENCRYPTION_KEY,
            )
            .attach_proxy_node_repository_for_tests(sample_files_proxy_node_repository([
                "proxy-node-gemini-files-upload-local",
            ])),
        );
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .post(format!(
            "{gateway_url}/upload/v1beta/files?uploadType=resumable&key=client-files-upload-local-key"
        ))
        .header("x-goog-api-key", "client-header-key")
        .header(http::header::CONTENT_TYPE, "application/octet-stream")
        .header(TRACE_ID_HEADER, "trace-gemini-files-upload-local-123")
        .body("upload-local-bytes")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .json::<serde_json::Value>()
            .await
            .expect("json should parse"),
        json!({"file": {"name": "files/uploaded-local-123"}})
    );

    let seen_execution_runtime_request = seen_execution_runtime
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("execution runtime sync should be captured");
    assert_eq!(seen_execution_runtime_request.method, "POST");
    assert_eq!(
        seen_execution_runtime_request.url,
        "https://generativelanguage.googleapis.com/custom/upload/v1beta/files?uploadType=resumable"
    );
    assert_eq!(
        seen_execution_runtime_request.auth_header_value,
        "sk-upstream-gemini-files"
    );
    assert_eq!(
        seen_execution_runtime_request.content_type,
        "application/octet-stream"
    );
    assert_eq!(
        seen_execution_runtime_request.endpoint_tag,
        "gemini-files-upload-local"
    );
    assert_eq!(
        BASE64_STANDARD
            .decode(seen_execution_runtime_request.body_bytes_b64)
            .expect("execution runtime body should decode"),
        b"upload-local-bytes"
    );
    assert_eq!(
        seen_execution_runtime_request.proxy_node_id,
        "proxy-node-gemini-files-upload-local"
    );
    assert_eq!(
        seen_execution_runtime_request.transport_profile_id,
        "chrome_136"
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-gemini-files-upload-local-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[test]
fn gateway_executes_gemini_files_list_via_local_decision_gate_with_local_planning_only() {
    super::run_files_test(
        "gateway_executes_gemini_files_list_via_local_decision_gate_with_local_planning_only",
        gateway_executes_gemini_files_list_via_local_decision_gate_with_local_planning_only_impl,
    );
}

async fn gateway_executes_gemini_files_list_via_local_decision_gate_with_local_planning_only_impl()
{
    let execution_runtime_hits = Arc::new(Mutex::new(0usize));
    let execution_runtime_hits_clone = Arc::clone(&execution_runtime_hits);

    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new().route(
        "/v1beta/files",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("client-files-list-local-key")),
        sample_auth_snapshot("key-files-list-local-123", "user-files-list-local-123"),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_files_candidate_row(),
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let gemini_file_mapping_repository =
        Arc::new(super::InMemoryGeminiFileMappingRepository::seed([
            super::sample_owned_file_mapping("files/owned-list-file", "user-files-list-local-123"),
            super::sample_owned_file_mapping("files/other-list-file", "user-other"),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![sample_files_provider_catalog_provider()],
        vec![sample_files_provider_catalog_endpoint()],
        vec![sample_files_provider_catalog_key()],
    ));

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_tests(move |_plan| {
            *execution_runtime_hits_clone
                .lock()
                .expect("mutex should lock") += 1;
            Err(crate::GatewayError::Internal(
                "local files listing must not execute upstream".to_string(),
            ))
        })
        .with_data_state_for_tests(
            aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidate_and_gemini_file_mapping_repositories_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                gemini_file_mapping_repository,
                DEV_ENCRYPTION_KEY,
            ),
        );
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/v1beta/files?pageSize=20&key=client-files-list-local-key"
        ))
        .header("x-goog-api-key", "client-header-key")
        .header(TRACE_ID_HEADER, "trace-gemini-files-list-local-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["files"].as_array().map(Vec::len), Some(1));
    assert_eq!(payload["files"][0]["name"], "files/owned-list-file");
    assert_eq!(
        *execution_runtime_hits.lock().expect("mutex should lock"),
        0
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-gemini-files-list-local-123")
        .await
        .expect("request candidate trace should read");
    assert!(stored_candidates.is_empty());

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[test]
fn gateway_executes_gemini_files_delete_via_local_decision_gate_with_local_planning_only() {
    super::run_files_test(
        "gateway_executes_gemini_files_delete_via_local_decision_gate_with_local_planning_only",
        gateway_executes_gemini_files_delete_via_local_decision_gate_with_local_planning_only_impl,
    );
}

async fn gateway_executes_gemini_files_delete_via_local_decision_gate_with_local_planning_only_impl(
) {
    #[derive(Debug, Clone)]
    struct SeenExecutionRuntimeSyncRequest {
        method: String,
        url: String,
        auth_header_value: String,
    }

    let seen_execution_runtime = Arc::new(Mutex::new(None::<SeenExecutionRuntimeSyncRequest>));
    let seen_execution_runtime_clone = Arc::clone(&seen_execution_runtime);

    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new().route(
        "/v1beta/files/files/abc-123",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("client-files-delete-local-key")),
        sample_auth_snapshot("key-files-delete-local-123", "user-files-delete-local-123"),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_files_candidate_row(),
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let gemini_file_mapping_repository =
        Arc::new(super::InMemoryGeminiFileMappingRepository::seed([
            super::sample_owned_file_mapping("files/abc-123", "user-files-delete-local-123"),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![sample_files_provider_catalog_provider()],
        vec![sample_files_provider_catalog_endpoint()],
        vec![sample_files_provider_catalog_key()],
    ));

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway_state = AppState::new()
        .expect("gateway should build")
        // Test builds only route non-POST requests to local execution when an
        // execution-runtime override is configured. The runtime itself is the
        // in-process closure below, so this marker starts no server.
        .with_mock_execution_runtime("in-process-sync-execution-runtime")
        .with_execution_runtime_sync_override_for_tests(move |plan| {
            *seen_execution_runtime_clone
                .lock()
                .expect("mutex should lock") = Some(SeenExecutionRuntimeSyncRequest {
                method: plan.method.clone(),
                url: plan.url.clone(),
                auth_header_value: plan
                    .headers
                    .get("x-goog-api-key")
                    .cloned()
                    .unwrap_or_default(),
            });
            serde_json::from_value(json!({
                "request_id": "trace-gemini-files-delete-local-123",
                "status_code": 200,
                "headers": {
                    "content-type": "application/json"
                },
                "body": {
                    "json_body": {}
                },
                "telemetry": {
                    "elapsed_ms": 17
                }
            }))
            .map_err(|error| crate::GatewayError::Internal(error.to_string()))
        })
        .with_data_state_for_tests(
            aether_gateway_data::GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidate_and_gemini_file_mapping_repositories_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                gemini_file_mapping_repository,
                DEV_ENCRYPTION_KEY,
            ),
        );
    let gateway = build_router_with_state(gateway_state);
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .delete(format!(
            "{gateway_url}/v1beta/files/files/abc-123?key=client-files-delete-local-key"
        ))
        .header("x-goog-api-key", "client-header-key")
        .header(TRACE_ID_HEADER, "trace-gemini-files-delete-local-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .json::<serde_json::Value>()
            .await
            .expect("json should parse"),
        json!({})
    );

    let seen_execution_runtime_request = seen_execution_runtime
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("execution runtime sync should be captured");
    assert_eq!(seen_execution_runtime_request.method, "DELETE");
    assert_eq!(
        seen_execution_runtime_request.url,
        "https://generativelanguage.googleapis.com/v1beta/files/files/abc-123"
    );
    assert_eq!(
        seen_execution_runtime_request.auth_header_value,
        "sk-upstream-gemini-files"
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-gemini-files-delete-local-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}
