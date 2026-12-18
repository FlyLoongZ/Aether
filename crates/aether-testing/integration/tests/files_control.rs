//! Gemini Files gateway control scenarios migrated out of the gateway crate.
//!
//! These cover the locally-denied / locally-routed control decisions that do
//! not need a successful upstream execution. Assertions, hit counters and
//! response shapes are preserved from `apps/aether-gateway/src/tests/files`.

use std::sync::{Arc, Mutex};

use aether_contracts::headers::{EXECUTION_PATH_HEADER, TRACE_ID_HEADER};
use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus,
};
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::gemini_file_mappings::InMemoryGeminiFileMappingRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_gateway::{build_router, build_router_with_state, AppState};
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::routing::any;
use axum::Router;
use serde_json::json;

use aether_integration_tests::support::files_support::{
    hash_api_key, sample_files_auth_snapshot, sample_files_candidate_row,
    sample_files_provider_catalog_endpoint, sample_files_provider_catalog_key,
    sample_files_provider_catalog_provider, sample_owned_file_mapping,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_locally_denies_gemini_files_download_control_sync_even_with_opt_in_headers_when_execution_runtime_missing(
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

    let _upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    let gateway = SpawnedServer::start(build_router().expect("gateway should build"))
        .await
        .expect("gateway should start");

    let response = reqwest::Client::new()
        .get(format!(
            "{}/v1beta/files/file-123:download?alt=media",
            gateway.base_url()
        ))
        .header(TRACE_ID_HEADER, "trace-files-download-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["detail"], "File not found");

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_locally_denies_gemini_files_download_control_sync_without_opt_in_header_when_execution_runtime_missing(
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

    let _upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    let gateway = SpawnedServer::start(build_router().expect("gateway should build"))
        .await
        .expect("gateway should start");

    let response = reqwest::Client::new()
        .get(format!(
            "{}/v1beta/files/file-123:download?alt=media",
            gateway.base_url()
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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_skips_gemini_files_download_control_sync_without_opt_in_header() {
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

    let _upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    let gateway = SpawnedServer::start(build_router().expect("gateway should build"))
        .await
        .expect("gateway should start");

    let response = reqwest::Client::new()
        .get(format!(
            "{}/v1beta/files/file-123:download?alt=media",
            gateway.base_url()
        ))
        .header(TRACE_ID_HEADER, "trace-files-download-local-only-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["detail"], "File not found");

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_rejects_gemini_files_get_key_mismatch_without_fallback_and_allows_creation_key() {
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
            sample_files_auth_snapshot("key-files-local-123", "user-files-local-123"),
        ),
        (
            Some(hash_api_key("client-files-local-rotated-key")),
            sample_files_auth_snapshot("key-files-local-rotated-123", "user-files-local-123"),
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

    let _upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_testkit(move |plan| {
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
            .map_err(|error| error.to_string())
        })
        .with_data_state_for_testkit(
            GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidate_and_gemini_file_mapping_repositories_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                gemini_file_mapping_repository,
                DEVELOPMENT_ENCRYPTION_KEY,
            ),
        );
    let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");

    let mismatch_response = reqwest::Client::new()
        .get(format!(
            "{}/v1beta/files/key-mismatch?key=client-files-local-key",
            gateway.base_url()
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
            "DELETE" => client.delete(format!(
                "{}{path}?key=client-files-local-key",
                gateway.base_url()
            )),
            _ if path.contains('?') => client.get(format!(
                "{}{path}&key=client-files-local-key",
                gateway.base_url()
            )),
            _ => client.get(format!(
                "{}{path}?key=client-files-local-key",
                gateway.base_url()
            )),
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
            "{}/v1beta/files/files/abc-123?view=FULL&key=client-files-local-rotated-key",
            gateway.base_url()
        ))
        .header("x-goog-api-key", "client-header-key")
        .header(TRACE_ID_HEADER, "trace-gemini-files-local-123")
        .send()
        .await
        .expect("request should succeed");

    let status = response.status();
    let body = response.text().await.expect("body should read");
    assert_eq!(status, StatusCode::OK, "body={body}");
    assert_eq!(body, "{\"name\":\"files/abc-123\"}");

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
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_rejects_non_post_gemini_upload_without_hitting_fallback_probe() {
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

    let _upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    let gateway = SpawnedServer::start(build_router().expect("gateway should build"))
        .await
        .expect("gateway should start");

    let response = reqwest::Client::new()
        .get(format!("{}/upload/v1beta/files", gateway.base_url()))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["detail"], "Method not allowed");
    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}
