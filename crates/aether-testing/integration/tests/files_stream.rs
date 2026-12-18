//! Gemini Files streaming scenarios migrated out of the gateway crate.
//!
//! The download case scripts the frame-stream NDJSON response so the real
//! client-facing stream pipeline runs; the upload-control cases assert the
//! locally-denied path when no execution runtime is available.

use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use aether_contracts::headers::TRACE_ID_HEADER;
use aether_contracts::{StreamFrame, StreamFramePayload, StreamFrameType};
use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::candidates::RequestCandidateStatus;
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::gemini_file_mappings::InMemoryGeminiFileMappingRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_gateway::{build_router, build_router_with_state, AppState};
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::any;
use axum::Router;
use serde_json::json;

use aether_integration_tests::support::files_support::{
    hash_api_key, sample_files_auth_snapshot, sample_files_candidate_row,
    sample_files_provider_catalog_endpoint, sample_files_provider_catalog_key,
    sample_files_provider_catalog_provider, sample_files_proxy_node_repository,
    sample_owned_file_mapping,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_executes_gemini_files_download_via_local_decision_gate_with_local_planning_only() {
    #[derive(Debug, Clone)]
    struct SeenExecutionRuntimeStreamRequest {
        method: String,
        url: String,
        auth_header_value: String,
        endpoint_tag: String,
        proxy_node_id: String,
        transport_profile_id: String,
    }

    let seen_execution_runtime = Arc::new(Mutex::new(None::<SeenExecutionRuntimeStreamRequest>));
    let seen_execution_runtime_clone = Arc::clone(&seen_execution_runtime);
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

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("client-files-download-local-key")),
        sample_files_auth_snapshot(
            "key-files-download-local-123",
            "user-files-download-local-123",
        ),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_files_candidate_row(),
        ]));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let gemini_file_mapping_repository = Arc::new(InMemoryGeminiFileMappingRepository::seed([
        sample_owned_file_mapping("files/file-123", "user-files-download-local-123"),
    ]));
    let mut provider = sample_files_provider_catalog_provider();
    provider.proxy = Some(json!({"url":"http://provider-proxy.internal:8080"}));
    let mut endpoint = sample_files_provider_catalog_endpoint();
    endpoint.custom_path = Some("/custom/v1beta/files/file-123:download".to_string());
    endpoint.header_rules = Some(
        json!([{"action":"set","key":"x-endpoint-tag","value":"gemini-files-download-local"}]),
    );
    let mut key = sample_files_provider_catalog_key();
    key.proxy = Some(json!({"enabled": true, "node_id":"proxy-node-gemini-files-download-local"}));
    key.fingerprint = Some(json!({"transport_profile":"chrome_136"}));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        vec![endpoint],
        vec![key],
    ));

    let _upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_stream_override_for_testkit(move |plan| {
            *seen_execution_runtime_clone
                .lock()
                .expect("mutex should lock") = Some(SeenExecutionRuntimeStreamRequest {
                method: plan.method.clone(),
                url: plan.url.clone(),
                auth_header_value: plan
                    .headers
                    .get("x-goog-api-key")
                    .cloned()
                    .unwrap_or_default(),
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

            let frames = [
                StreamFrame {
                    frame_type: StreamFrameType::Headers,
                    payload: StreamFramePayload::Headers {
                        status_code: 200,
                        headers: std::collections::BTreeMap::from([(
                            "content-type".to_string(),
                            "application/octet-stream".to_string(),
                        )]),
                        response_observation: None,
                    },
                },
                StreamFrame {
                    frame_type: StreamFrameType::Data,
                    payload: StreamFramePayload::Data {
                        text: Some("file-bytes".to_string()),
                        chunk_b64: None,
                    },
                },
                StreamFrame {
                    frame_type: StreamFrameType::Eof,
                    payload: StreamFramePayload::Eof { summary: None },
                },
            ];

            let body = frames.into_iter().map(|frame| {
                let line = serde_json::to_string(&frame).expect("frame should serialize");
                Ok::<_, Infallible>(Bytes::from(format!("{line}\n")))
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
        .with_data_state_for_testkit(
            GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidate_and_gemini_file_mapping_repositories_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                gemini_file_mapping_repository,
                DEVELOPMENT_ENCRYPTION_KEY,
            )
            .attach_proxy_node_repository_for_tests(sample_files_proxy_node_repository([
                "proxy-node-gemini-files-download-local",
            ])),
        );
    let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");

    let response = reqwest::Client::new()
        .get(format!(
            "{}/v1beta/files/file-123:download?alt=media&key=client-files-download-local-key",
            gateway.base_url()
        ))
        .header("x-goog-api-key", "client-header-key")
        .header(TRACE_ID_HEADER, "trace-gemini-files-download-local-123")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.text().await.expect("body should read"),
        "file-bytes"
    );

    let seen_execution_runtime_request = seen_execution_runtime
        .lock()
        .expect("mutex should lock")
        .clone()
        .expect("execution runtime stream should be captured");
    assert_eq!(seen_execution_runtime_request.method, "GET");
    assert_eq!(
        seen_execution_runtime_request.url,
        "https://generativelanguage.googleapis.com/custom/v1beta/files/file-123:download?alt=media"
    );
    assert_eq!(
        seen_execution_runtime_request.auth_header_value,
        "sk-upstream-gemini-files"
    );
    assert_eq!(
        seen_execution_runtime_request.endpoint_tag,
        "gemini-files-download-local"
    );
    assert_eq!(
        seen_execution_runtime_request.proxy_node_id,
        "proxy-node-gemini-files-download-local"
    );
    assert_eq!(
        seen_execution_runtime_request.transport_profile_id,
        "chrome_136"
    );

    let stored_candidates =
        aether_integration_tests::support::files_support::wait_for_request_candidate_status(
            request_candidate_repository.as_ref(),
            "trace-gemini-files-download-local-123",
            RequestCandidateStatus::Success,
        )
        .await;
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_locally_denies_gemini_files_upload_control_sync_with_opt_in_headers_when_execution_runtime_missing(
) {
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
        .post(format!(
            "{}/upload/v1beta/files?uploadType=resumable",
            gateway.base_url()
        ))
        .header(http::header::CONTENT_TYPE, "application/octet-stream")
        .body("upload-body-bytes")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["error"]["type"], "http_error");
    assert_eq!(
        payload["error"]["message"],
        "当前 Gemini Files 请求无法在本地执行：没有匹配到可用的执行路径"
    );

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_locally_denies_gemini_files_upload_control_sync_without_opt_in_header() {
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
        .post(format!(
            "{}/upload/v1beta/files?uploadType=resumable",
            gateway.base_url()
        ))
        .header(http::header::CONTENT_TYPE, "application/octet-stream")
        .body("upload-body-bytes")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let payload: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(payload["error"]["type"], "http_error");
    assert_eq!(
        payload["error"]["message"],
        "当前 Gemini Files 请求无法在本地执行：没有匹配到可用的执行路径"
    );

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}
