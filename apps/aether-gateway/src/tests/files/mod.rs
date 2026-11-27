use super::{
    any, build_router, build_router_with_state, json, start_server, AppState, Arc, Body, Bytes,
    HeaderValue, Infallible, Mutex, Request, Response, Router, StatusCode, EXECUTION_PATH_HEADER,
    TRACE_ID_HEADER,
};
use crate::tests::DEV_ENCRYPTION_KEY;
use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::candidate_selection::{
    StoredMinimalCandidateSelectionRow, StoredProviderModelMapping,
};
use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus,
};
use aether_data_contracts::repository::gemini_file_mappings::StoredGeminiFileMapping;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::proxy_nodes::StoredProxyNode;
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::gemini_file_mappings::InMemoryGeminiFileMappingRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_data_memory::proxy_nodes::InMemoryProxyNodeRepository;

mod registry_cleanup;
mod stream;
mod sync;

fn run_files_test<F, Fut>(test_name: &'static str, make_future: F)
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + 'static,
{
    crate::tests::run_async_test_on_large_stack(
        test_name,
        crate::tests::LARGE_TEST_STACK_BYTES,
        make_future,
    );
}

pub(super) use crate::tests::hash_api_key;

fn sample_auth_snapshot(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    crate::tests::support::sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["gemini"]),
        serde_json::json!(["gemini:files"]),
        serde_json::json!(["gemini-2.5-pro"]),
    )
}

fn sample_files_candidate_row() -> StoredMinimalCandidateSelectionRow {
    StoredMinimalCandidateSelectionRow {
        provider_id: "provider-gemini-files-local-1".to_string(),
        provider_name: "gemini".to_string(),
        provider_type: "custom".to_string(),
        provider_priority: 10,
        provider_is_active: true,
        endpoint_id: "endpoint-gemini-files-local-1".to_string(),
        endpoint_api_format: "gemini:files".to_string(),
        endpoint_api_family: Some("gemini".to_string()),
        endpoint_kind: Some("files".to_string()),
        endpoint_is_active: true,
        key_id: "key-gemini-files-local-1".to_string(),
        key_name: "prod".to_string(),
        key_auth_type: "api_key".to_string(),
        key_is_active: true,
        key_api_formats: Some(vec!["gemini:files".to_string()]),
        key_allowed_models: None,
        key_capabilities: Some(serde_json::json!({"gemini_files": true})),
        key_internal_priority: 5,
        key_global_priority_by_format: Some(serde_json::json!({"gemini:files": 1})),
        model_id: "model-gemini-files-local-1".to_string(),
        global_model_id: "global-model-gemini-files-local-1".to_string(),
        global_model_name: "gemini-2.5-pro".to_string(),
        global_model_mappings: None,
        global_model_supports_streaming: Some(true),
        model_provider_model_name: "gemini-2.5-pro-upstream".to_string(),
        model_provider_model_mappings: Some(vec![StoredProviderModelMapping {
            name: "gemini-2.5-pro-upstream".to_string(),
            priority: 1,
            api_formats: Some(vec!["gemini:files".to_string()]),
            endpoint_ids: None,
            operations: None,
        }]),
        model_supports_streaming: Some(true),
        model_is_active: true,
        model_is_available: true,
    }
}

fn sample_files_provider_catalog_provider() -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        "provider-gemini-files-local-1".to_string(),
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
        None,
        Some(20.0),
        None,
        None,
    )
}

fn sample_files_provider_catalog_endpoint() -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        "endpoint-gemini-files-local-1".to_string(),
        "provider-gemini-files-local-1".to_string(),
        "gemini:files".to_string(),
        Some("gemini".to_string()),
        Some("files".to_string()),
        true,
    )
    .expect("endpoint should build")
    .with_transport_fields(
        "https://generativelanguage.googleapis.com".to_string(),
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

fn sample_files_provider_catalog_key() -> StoredProviderCatalogKey {
    let bootstrap = crate::tests::support::credential_fixture_state();
    StoredProviderCatalogKey::new(
        "key-gemini-files-local-1".to_string(),
        "provider-gemini-files-local-1".to_string(),
        "prod".to_string(),
        "api_key".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(serde_json::json!(["gemini:files"])),
        bootstrap
            .seal_provider_catalog_key_api_key(
                "provider-gemini-files-local-1",
                "key-gemini-files-local-1",
                "sk-upstream-gemini-files",
            )
            .expect("api key should encrypt"),
        None,
        Some(serde_json::json!({"gemini_files": true})),
        Some(serde_json::json!({"gemini:files": 1})),
        None,
        None,
        None,
        None,
    )
    .expect("key transport should build")
}

pub(super) fn sample_files_proxy_node_repository<I, S>(
    node_ids: I,
) -> Arc<InMemoryProxyNodeRepository>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let nodes = node_ids.into_iter().map(|node_id| {
        let node_id = node_id.as_ref();
        StoredProxyNode::new(
            node_id.to_string(),
            format!("files-test-{node_id}"),
            "127.0.0.1".to_string(),
            1,
            "online".to_string(),
        )
        .expect("files test proxy node should build")
        .with_manual_proxy_fields(Some("http://127.0.0.1:1".to_string()), None, None)
        .with_node_generation(format!("files-test-generation-{node_id}"))
    });
    Arc::new(InMemoryProxyNodeRepository::seed(nodes))
}

fn ts(secs: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0)
        .expect("test timestamp should be in range")
}

fn sample_owned_file_mapping(file_name: &str, user_id: &str) -> StoredGeminiFileMapping {
    let mut mapping = StoredGeminiFileMapping::new(
        format!("mapping-{user_id}-{file_name}"),
        file_name.to_string(),
        "key-gemini-files-local-1".to_string(),
        ts(1_700_000_000_000),
        ts(4_102_444_800),
    )
    .expect("file mapping should build");
    mapping.user_id = Some(user_id.to_string());
    mapping
}

#[test]
fn gateway_locally_denies_gemini_files_download_control_sync_even_with_opt_in_headers_when_execution_runtime_missing(
) {
    run_files_test("gateway_locally_denies_gemini_files_download_control_sync_even_with_opt_in_headers_when_execution_runtime_missing", gateway_locally_denies_gemini_files_download_control_sync_even_with_opt_in_headers_when_execution_runtime_missing_impl);
}

async fn gateway_locally_denies_gemini_files_download_control_sync_even_with_opt_in_headers_when_execution_runtime_missing_impl(
) {
    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new().route(
        "/v1beta/files/file-123:download",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router().expect("gateway should build");
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/v1beta/files/file-123:download?alt=media"
        ))
        .header(TRACE_ID_HEADER, "trace-files-download-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["detail"], "File not found");

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[test]
fn gateway_locally_denies_gemini_files_download_control_sync_without_opt_in_header_when_execution_runtime_missing(
) {
    run_files_test("gateway_locally_denies_gemini_files_download_control_sync_without_opt_in_header_when_execution_runtime_missing", gateway_locally_denies_gemini_files_download_control_sync_without_opt_in_header_when_execution_runtime_missing_impl);
}

async fn gateway_locally_denies_gemini_files_download_control_sync_without_opt_in_header_when_execution_runtime_missing_impl(
) {
    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);
    let public_execution_path = Arc::new(Mutex::new(None::<String>));
    let public_execution_path_clone = Arc::clone(&public_execution_path);

    let upstream = Router::new().route(
        "/v1beta/files/file-123:download",
        any(move |request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            let public_execution_path_inner = Arc::clone(&public_execution_path_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                *public_execution_path_inner
                    .lock()
                    .expect("mutex should lock") = Some(
                    request
                        .headers()
                        .get(EXECUTION_PATH_HEADER)
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default()
                        .to_string(),
                );
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router().expect("gateway should build");
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/v1beta/files/file-123:download?alt=media"
        ))
        .header(TRACE_ID_HEADER, "trace-files-download-public-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["detail"], "File not found");

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
    assert_eq!(
        public_execution_path
            .lock()
            .expect("mutex should lock")
            .clone()
            .as_deref(),
        None
    );

    gateway_handle.abort();
    upstream_handle.abort();
}

#[test]
fn gateway_skips_gemini_files_download_control_sync_without_opt_in_header() {
    run_files_test(
        "gateway_skips_gemini_files_download_control_sync_without_opt_in_header",
        gateway_skips_gemini_files_download_control_sync_without_opt_in_header_impl,
    );
}

async fn gateway_skips_gemini_files_download_control_sync_without_opt_in_header_impl() {
    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new().route(
        "/v1beta/files/file-123:download",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router().expect("gateway should build");
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/v1beta/files/file-123:download?alt=media"
        ))
        .header(TRACE_ID_HEADER, "trace-files-download-local-only-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["detail"], "File not found");

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[test]
fn gateway_rejects_gemini_files_get_key_mismatch_without_fallback_and_allows_creation_key() {
    run_files_test(
        "gateway_rejects_gemini_files_get_key_mismatch_without_fallback_and_allows_creation_key",
        gateway_rejects_gemini_files_get_key_mismatch_without_fallback_and_allows_creation_key_impl,
    );
}

async fn gateway_rejects_gemini_files_get_key_mismatch_without_fallback_and_allows_creation_key_impl(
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

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![
        (
            Some(hash_api_key("client-files-local-key")),
            sample_auth_snapshot("key-files-local-123", "user-files-local-123"),
        ),
        (
            Some(hash_api_key("client-files-local-rotated-key")),
            sample_auth_snapshot("key-files-local-rotated-123", "user-files-local-123"),
        ),
    ]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_files_candidate_row(),
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let mut mismatched_key_mapping =
        sample_owned_file_mapping("files/key-mismatch", "user-files-local-123");
    mismatched_key_mapping.key_id = "key-gemini-files-other".to_string();
    let gemini_file_mapping_repository = Arc::new(InMemoryGeminiFileMappingRepository::seed([
        sample_owned_file_mapping("files/abc-123", "user-files-local-123"),
        sample_owned_file_mapping("files/foreign", "user-files-foreign-123"),
        mismatched_key_mapping,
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
                "request_id": "trace-gemini-files-local-123",
                "status_code": 200,
                "headers": {
                    "content-type": "application/json"
                },
                "body": {
                    "json_body": {
                        "name": "files/abc-123"
                    }
                },
                "telemetry": {
                    "elapsed_ms": 19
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

    let mismatch_response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/v1beta/files/key-mismatch?key=client-files-local-key"
        ))
        .header("x-goog-api-key", "client-header-key")
        .header(TRACE_ID_HEADER, "trace-gemini-files-key-mismatch-local-123")
        .send()
        .await
        .expect("key mismatch request should complete");

    assert_eq!(mismatch_response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        seen_execution_runtime
            .lock()
            .expect("mutex should lock")
            .is_none(),
        "a candidate using a different creation key must not execute"
    );
    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    let client = reqwest::Client::new();
    for (method, path) in [
        ("GET", "/v1beta/files/foreign"),
        ("DELETE", "/v1beta/files/foreign"),
        ("GET", "/v1beta/files/foreign:download?alt=media"),
    ] {
        let request = match method {
            "DELETE" => client.delete(format!("{gateway_url}{path}?key=client-files-local-key")),
            _ if path.contains('?') => {
                client.get(format!("{gateway_url}{path}&key=client-files-local-key"))
            }
            _ => client.get(format!("{gateway_url}{path}?key=client-files-local-key")),
        };
        let foreign_response = request
            .header("x-goog-api-key", "client-header-key")
            .send()
            .await
            .expect("foreign file request should complete");
        assert_eq!(foreign_response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            foreign_response
                .json::<serde_json::Value>()
                .await
                .expect("foreign response should be JSON"),
            json!({"detail": "File not found"})
        );
    }
    assert!(
        seen_execution_runtime
            .lock()
            .expect("mutex should lock")
            .is_none(),
        "cross-user file requests must not reach execution runtime"
    );

    let response = client
        .get(format!(
            "{gateway_url}/v1beta/files/files/abc-123?view=FULL&key=client-files-local-rotated-key"
        ))
        .header("x-goog-api-key", "client-header-key")
        .header(TRACE_ID_HEADER, "trace-gemini-files-local-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.text().await.expect("body should read"),
        "{\"name\":\"files/abc-123\"}"
    );

    let seen_execution_runtime_request = seen_execution_runtime
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("execution runtime sync should be captured");
    assert_eq!(seen_execution_runtime_request.method, "GET");
    assert_eq!(
        seen_execution_runtime_request.url,
        "https://generativelanguage.googleapis.com/v1beta/files/files/abc-123?view=FULL"
    );
    assert_eq!(
        seen_execution_runtime_request.auth_header_value,
        "sk-upstream-gemini-files"
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-gemini-files-local-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}

#[test]
fn gateway_rejects_non_post_gemini_upload_without_hitting_fallback_probe() {
    run_files_test(
        "gateway_rejects_non_post_gemini_upload_without_hitting_fallback_probe",
        gateway_rejects_non_post_gemini_upload_without_hitting_fallback_probe_impl,
    );
}

async fn gateway_rejects_non_post_gemini_upload_without_hitting_fallback_probe_impl() {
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

    let (_upstream_url, upstream_handle) = start_server(upstream).await;
    let gateway = build_router().expect("gateway should build");
    let (gateway_url, gateway_handle) = start_server(gateway).await;

    let response = reqwest::Client::new()
        .get(format!("{gateway_url}/upload/v1beta/files"))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["detail"], "Method not allowed");
    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);

    gateway_handle.abort();
    upstream_handle.abort();
}
