//! Usage-direct integration scenarios migrated out of the gateway crate.
//!
//! These cover the eagerly-persisted active/pending usage rows the direct
//! (non-proxy) decision path writes, with the execution runtime scripted in
//! process through the public testkit surface.

use std::convert::Infallible;
use std::sync::Arc;

use aether_contracts::headers::TRACE_ID_HEADER;
use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::usage::UsageReadRepository;
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_data_memory::usage::InMemoryUsageReadRepository;
use aether_gateway::{build_router_with_state, AppState, UsageRuntimeConfig};
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use axum::body::Body;
use axum::body::Bytes;
use axum::response::Response;
use http::header::HeaderValue;
use http::StatusCode;
use serde_json::json;

use aether_integration_tests::support::usage_support::{
    hash_api_key, sample_local_openai_auth_snapshot, sample_local_openai_candidate_row,
    sample_local_openai_endpoint, sample_local_openai_key, sample_local_openai_provider,
};

fn large_request_body(stream: bool) -> String {
    let large_message = "x".repeat(128 * 1024);
    serde_json::to_string(&json!({
        "model": "gpt-5",
        "messages": [{"role": "user", "content": large_message}],
        "stream": stream
    }))
    .expect("request body should encode")
}

/// Scripted NDJSON frames whose `headers` line is released immediately and
/// whose `data` lines wait for the test. The normal stream pipeline records the
/// pending usage row before it reads the headers frame, so holding the data
/// lines keeps that row observable while the client still has no body bytes.
fn scripted_stream_body_with_held_data(
    frames: &'static str,
    allow_execution_response: Arc<tokio::sync::Notify>,
) -> Body {
    let headers_line_end = frames
        .find('\n')
        .map(|index| index + 1)
        .expect("scripted stream should start with a headers frame line");
    let (headers_frame, remaining_frames) = frames.split_at(headers_line_end);
    let headers_frame = Bytes::copy_from_slice(headers_frame.as_bytes());
    let remaining_frames = Bytes::copy_from_slice(remaining_frames.as_bytes());
    Body::from_stream(async_stream::stream! {
        yield Ok::<_, Infallible>(headers_frame);
        allow_execution_response.notified().await;
        yield Ok::<_, Infallible>(remaining_frames);
    })
}

/// Active ("streaming") usage is persisted on the shared usage background
/// runtime, so a scripted sync runtime can wait for it while the execution
/// result is still pending. This replaces the HTTP round-trip the old mock
/// used to keep the execution request open.
fn wait_for_active_usage_for_override(
    repository: &InMemoryUsageReadRepository,
    request_id: &str,
) -> Option<aether_data_contracts::repository::usage::StoredRequestUsageAudit> {
    use futures_util::FutureExt as _;

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let observed = repository
            .find_by_request_id(request_id)
            .now_or_never()
            .expect("in-memory usage lookup should resolve immediately")
            .expect("usage lookup should succeed");
        if observed
            .as_ref()
            .is_some_and(|usage| usage.status == "streaming")
        {
            return observed;
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_records_usage_for_execution_runtime_sync_when_runtime_enabled() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-usage-sync")),
        sample_local_openai_auth_snapshot("api-key-usage-sync-123", "user-usage-sync-123"),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_local_openai_candidate_row(),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![sample_local_openai_provider()],
        vec![sample_local_openai_endpoint()],
        vec![sample_local_openai_key()],
    ));

    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_sync_execution_result_for_testkit(json!({
            "request_id": "req-usage-sync-123",
            "status_code": 200,
            "headers": {
                "content-type": "application/json"
            },
            "body": {
                "json_body": {
                    "id": "chatcmpl-usage-sync-123",
                    "usage": {
                        "input_tokens": 3,
                        "output_tokens": 5,
                        "total_tokens": 8
                    }
                }
            },
            "telemetry": {
                "elapsed_ms": 45
            }
        }))
        .with_data_state_for_testkit(
                GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                    auth_repository,
                    candidate_selection_repository,
                    provider_catalog_repository,
                    Arc::clone(&request_candidate_repository),
                    Arc::clone(&usage_repository),
                    DEVELOPMENT_ENCRYPTION_KEY,
                ),
            )
            .with_usage_runtime_for_testkit(UsageRuntimeConfig {
                enabled: true,
                ..UsageRuntimeConfig::default()
            });
    let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");
    let gateway_url = gateway.base_url().to_string();

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-usage-sync",
        )
        .header(TRACE_ID_HEADER, "req-usage-sync-123")
        .body("{\"model\":\"gpt-5\",\"messages\":[]}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);

    let mut stored = None;
    for _ in 0..50 {
        stored = usage_repository
            .find_by_request_id("req-usage-sync-123")
            .await
            .expect("usage lookup should succeed");
        if stored
            .as_ref()
            .is_some_and(|usage| usage.status == "completed")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let stored = stored.expect("usage should be recorded");
    assert_eq!(stored.status, "completed");
    assert_eq!(stored.billing_status, "pending");
    assert_eq!(stored.total_tokens, 8);
    assert_eq!(stored.response_time_ms, Some(45));
    assert_eq!(stored.user_id.as_deref(), Some("user-usage-sync-123"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_records_active_usage_before_execution_runtime_sync_result_arrives() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let execution_hits = Arc::new(std::sync::Mutex::new(0usize));
    let active_usage = Arc::new(std::sync::Mutex::new(None));
    let execution_hits_for_override = Arc::clone(&execution_hits);
    let active_usage_for_override = Arc::clone(&active_usage);
    let usage_repository_for_override = Arc::clone(&usage_repository);

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-usage-sync-pending")),
        sample_local_openai_auth_snapshot(
            "api-key-usage-sync-pending-123",
            "user-usage-sync-pending-123",
        ),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_local_openai_candidate_row(),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![sample_local_openai_provider()],
        vec![sample_local_openai_endpoint()],
        vec![sample_local_openai_key()],
    ));

    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_testkit(move |plan| {
            *execution_hits_for_override
                .lock()
                .expect("mutex should lock") += 1;
            // The active usage row is persisted on the shared usage background
            // runtime, so wait for it here while the sync result is still
            // pending; this keeps the ordering assertion the HTTP mock used to
            // make by holding the execution request open.
            let active = wait_for_active_usage_for_override(
                usage_repository_for_override.as_ref(),
                &plan.request_id,
            )
            .ok_or_else(|| "active usage should be recorded before the sync result resolves".to_string())?;
            *active_usage_for_override
                .lock()
                .expect("mutex should lock") = Some(active);
            Ok(serde_json::from_value::<aether_contracts::ExecutionResult>(json!({
                "request_id": "req-usage-sync-pending-123",
                "status_code": 200,
                "headers": {
                    "content-type": "application/json"
                },
                "body": {
                    "json_body": {
                        "id": "chatcmpl-usage-sync-pending-123",
                        "usage": {
                            "input_tokens": 3,
                            "output_tokens": 5,
                            "total_tokens": 8
                        }
                    }
                },
                "telemetry": {
                    "elapsed_ms": 45
                }
            }))
            .expect("scripted sync execution result should deserialize"))
        })
        .with_data_state_for_testkit(
                GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                    auth_repository,
                    candidate_selection_repository,
                    provider_catalog_repository,
                    Arc::clone(&request_candidate_repository),
                    Arc::clone(&usage_repository),
                    DEVELOPMENT_ENCRYPTION_KEY,
                ),
            )
            .with_usage_runtime_for_testkit(UsageRuntimeConfig {
                enabled: true,
                ..UsageRuntimeConfig::default()
            });
    let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");
    let gateway_url = gateway.base_url().to_string();

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-usage-sync-pending",
        )
        .header(TRACE_ID_HEADER, "req-usage-sync-pending-123")
        .body("{\"model\":\"gpt-5\",\"messages\":[]}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);

    let active = active_usage
        .lock()
        .expect("mutex should lock")
        .take()
        .expect("active usage should be captured while the sync result is pending");
    assert_eq!(active.status, "streaming");
    assert_eq!(active.billing_status, "pending");
    assert_eq!(active.status_code, None);
    assert_eq!(active.first_byte_time_ms, None);
    assert_eq!(active.response_time_ms, None);
    assert_eq!(*execution_hits.lock().expect("mutex should lock"), 1);

    let mut stored = None;
    for _ in 0..50 {
        stored = usage_repository
            .find_by_request_id("req-usage-sync-pending-123")
            .await
            .expect("usage lookup should succeed");
        if stored.as_ref().is_some_and(|row| row.status == "completed") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let stored = stored.expect("usage should be finalized");
    assert_eq!(stored.status, "completed");
    assert_eq!(stored.response_time_ms, Some(45));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_keeps_active_sync_usage_lightweight_for_large_request_body() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let execution_hits = Arc::new(std::sync::Mutex::new(0usize));
    let active_usage = Arc::new(std::sync::Mutex::new(None));
    let execution_hits_for_override = Arc::clone(&execution_hits);
    let active_usage_for_override = Arc::clone(&active_usage);
    let usage_repository_for_override = Arc::clone(&usage_repository);

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-usage-sync-large-pending")),
        sample_local_openai_auth_snapshot(
            "api-key-usage-sync-large-pending-123",
            "user-usage-sync-large-pending-123",
        ),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_local_openai_candidate_row(),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![sample_local_openai_provider()],
        vec![sample_local_openai_endpoint()],
        vec![sample_local_openai_key()],
    ));

    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_testkit(move |plan| {
            *execution_hits_for_override
                .lock()
                .expect("mutex should lock") += 1;
            // See `gateway_records_active_usage_before_execution_runtime_sync_result_arrives`:
            // wait for the active row while the sync result is still pending.
            let active = wait_for_active_usage_for_override(
                usage_repository_for_override.as_ref(),
                &plan.request_id,
            )
            .ok_or_else(|| "active usage should be recorded before the sync result resolves".to_string())?;
            *active_usage_for_override
                .lock()
                .expect("mutex should lock") = Some(active);
            Ok(serde_json::from_value::<aether_contracts::ExecutionResult>(json!({
                "request_id": "req-usage-sync-large-pending-123",
                "status_code": 200,
                "headers": {
                    "content-type": "application/json"
                },
                "body": {
                    "json_body": {
                        "id": "chatcmpl-usage-sync-large-pending-123",
                        "usage": {
                            "input_tokens": 3,
                            "output_tokens": 5,
                            "total_tokens": 8
                        }
                    }
                },
                "telemetry": {
                    "elapsed_ms": 45
                }
            }))
            .expect("scripted sync execution result should deserialize"))
        })
        .with_data_state_for_testkit(
                GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                    auth_repository,
                    candidate_selection_repository,
                    provider_catalog_repository,
                    Arc::clone(&request_candidate_repository),
                    Arc::clone(&usage_repository),
                    DEVELOPMENT_ENCRYPTION_KEY,
                ),
            )
            .with_usage_runtime_for_testkit(UsageRuntimeConfig {
                enabled: true,
                ..UsageRuntimeConfig::default()
            });
    let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");
    let gateway_url = gateway.base_url().to_string();

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-usage-sync-large-pending",
        )
        .header(TRACE_ID_HEADER, "req-usage-sync-large-pending-123")
        .body(large_request_body(false))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);

    let active = active_usage
        .lock()
        .expect("mutex should lock")
        .take()
        .expect("active usage should be captured while the sync result is pending");
    assert_eq!(active.status, "streaming");
    assert!(active.request_headers.is_none());
    assert!(!active
        .request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert!(active.provider_request_headers.is_none());
    assert!(!active
        .provider_request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert!(active.response_headers.is_none());
    assert!(active.client_response_headers.is_none());
    assert_eq!(*execution_hits.lock().expect("mutex should lock"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_records_pending_usage_before_execution_runtime_stream_headers_arrive() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let allow_execution_response = Arc::new(tokio::sync::Notify::new());
    let allow_execution_response_for_override = Arc::clone(&allow_execution_response);

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-stream-pending")),
        sample_local_openai_auth_snapshot(
            "api-key-usage-stream-pending-123",
            "user-usage-stream-pending-123",
        ),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_local_openai_candidate_row(),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![sample_local_openai_provider()],
        vec![sample_local_openai_endpoint()],
        vec![sample_local_openai_key()],
    ));
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_stream_override_for_testkit(move |_request| {
            let body = scripted_stream_body_with_held_data(
                concat!(
                    "{\"type\":\"headers\",\"payload\":{\"kind\":\"headers\",\"status_code\":200,\"headers\":{\"content-type\":\"text/event-stream\"}}}\n",
                    "{\"type\":\"data\",\"payload\":{\"kind\":\"data\",\"text\":\"data: {\\\"id\\\":\\\"chatcmpl-usage-stream-pending-123\\\",\\\"choices\\\":[{\\\"index\\\":0,\\\"delta\\\":{\\\"content\\\":\\\"hello\\\"}}],\\\"usage\\\":{\\\"input_tokens\\\":2,\\\"output_tokens\\\":4,\\\"total_tokens\\\":6}}\\n\\n\"}}\n",
                    "{\"type\":\"data\",\"payload\":{\"kind\":\"data\",\"text\":\"data: [DONE]\\n\\n\"}}\n",
                    "{\"type\":\"telemetry\",\"payload\":{\"kind\":\"telemetry\",\"telemetry\":{\"elapsed_ms\":51,\"ttfb_ms\":19}}}\n",
                    "{\"type\":\"eof\",\"payload\":{\"kind\":\"eof\"}}\n"
                ),
                Arc::clone(&allow_execution_response_for_override),
            );
            let mut response = Response::builder()
                .status(StatusCode::OK)
                .body(body)
                .expect("response should build");
            response.headers_mut().insert(
                http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/x-ndjson"),
            );
            Some(Ok(Some(response)))
        })
        .with_data_state_for_testkit(
            GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                usage_repository.clone(),
                DEVELOPMENT_ENCRYPTION_KEY,
            ),
        )
        .with_usage_runtime_for_testkit(UsageRuntimeConfig {
            enabled: true,
            ..UsageRuntimeConfig::default()
        });
    let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");
    let gateway_url = gateway.base_url().to_string();

    let request_task = tokio::spawn({
        let gateway_url = gateway_url.clone();
        async move {
            let response = reqwest::Client::new()
                .post(format!("{gateway_url}/v1/chat/completions"))
                .header(http::header::CONTENT_TYPE, "application/json")
                .header(
                    http::header::AUTHORIZATION,
                    "Bearer sk-client-openai-stream-pending",
                )
                .header(TRACE_ID_HEADER, "req-usage-stream-pending-123")
                .body("{\"model\":\"gpt-5\",\"messages\":[],\"stream\":true}")
                .send()
                .await
                .expect("request should succeed");
            let status = response.status();
            let body = response.text().await.expect("stream body should read");
            (status, body)
        }
    });

    let mut pending = None;
    for _ in 0..500 {
        pending = usage_repository
            .find_by_request_id("req-usage-stream-pending-123")
            .await
            .expect("usage lookup should succeed");
        if pending
            .as_ref()
            .is_some_and(|stored| stored.status == "pending")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let pending = pending.expect("pending usage should be recorded before stream headers arrive");
    assert_eq!(pending.status, "pending");
    assert_eq!(pending.billing_status, "pending");
    assert_eq!(pending.first_byte_time_ms, None);
    assert_eq!(pending.response_time_ms, None);

    allow_execution_response.notify_one();

    let (status, _body) = request_task.await.expect("request task should join");
    assert_eq!(status, StatusCode::OK);

    let mut stored = None;
    for _ in 0..50 {
        stored = usage_repository
            .find_by_request_id("req-usage-stream-pending-123")
            .await
            .expect("usage lookup should succeed");
        if stored.as_ref().is_some_and(|row| row.status == "completed") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let stored = stored.expect("usage should be finalized");
    assert_eq!(stored.status, "completed");
    assert!(stored.first_byte_time_ms.is_some());
    assert!(stored.response_time_ms >= stored.first_byte_time_ms);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_keeps_pending_stream_usage_lightweight_for_large_request_body() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let allow_execution_response = Arc::new(tokio::sync::Notify::new());
    let allow_execution_response_for_override = Arc::clone(&allow_execution_response);

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-stream-large-pending")),
        sample_local_openai_auth_snapshot(
            "api-key-usage-stream-large-pending-123",
            "user-usage-stream-large-pending-123",
        ),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_local_openai_candidate_row(),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![sample_local_openai_provider()],
        vec![sample_local_openai_endpoint()],
        vec![sample_local_openai_key()],
    ));
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_stream_override_for_testkit(move |_request| {
            let body = scripted_stream_body_with_held_data(
                concat!(
                    "{\"type\":\"headers\",\"payload\":{\"kind\":\"headers\",\"status_code\":200,\"headers\":{\"content-type\":\"text/event-stream\"}}}\n",
                    "{\"type\":\"data\",\"payload\":{\"kind\":\"data\",\"text\":\"data: {\\\"id\\\":\\\"chatcmpl-usage-stream-large-pending-123\\\",\\\"usage\\\":{\\\"input_tokens\\\":2,\\\"output_tokens\\\":4,\\\"total_tokens\\\":6}}\\n\\n\"}}\n",
                    "{\"type\":\"data\",\"payload\":{\"kind\":\"data\",\"text\":\"data: [DONE]\\n\\n\"}}\n",
                    "{\"type\":\"telemetry\",\"payload\":{\"kind\":\"telemetry\",\"telemetry\":{\"elapsed_ms\":51,\"ttfb_ms\":19}}}\n",
                    "{\"type\":\"eof\",\"payload\":{\"kind\":\"eof\"}}\n"
                ),
                Arc::clone(&allow_execution_response_for_override),
            );
            let mut response = Response::builder()
                .status(StatusCode::OK)
                .body(body)
                .expect("response should build");
            response.headers_mut().insert(
                http::header::CONTENT_TYPE,
                HeaderValue::from_static("application/x-ndjson"),
            );
            Some(Ok(Some(response)))
        })
        .with_data_state_for_testkit(
            GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                usage_repository.clone(),
                DEVELOPMENT_ENCRYPTION_KEY,
            ),
        )
        .with_usage_runtime_for_testkit(UsageRuntimeConfig {
            enabled: true,
            ..UsageRuntimeConfig::default()
        });
    let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");
    let gateway_url = gateway.base_url().to_string();

    let request_task = tokio::spawn({
        let gateway_url = gateway_url.clone();
        async move {
            let response = reqwest::Client::new()
                .post(format!("{gateway_url}/v1/chat/completions"))
                .header(http::header::CONTENT_TYPE, "application/json")
                .header(
                    http::header::AUTHORIZATION,
                    "Bearer sk-client-openai-stream-large-pending",
                )
                .header(TRACE_ID_HEADER, "req-usage-stream-large-pending-123")
                .body(large_request_body(true))
                .send()
                .await
                .expect("request should succeed");
            let status = response.status();
            let body = response.text().await.expect("stream body should read");
            (status, body)
        }
    });

    let mut pending = None;
    for _ in 0..500 {
        pending = usage_repository
            .find_by_request_id("req-usage-stream-large-pending-123")
            .await
            .expect("usage lookup should succeed");
        if pending
            .as_ref()
            .is_some_and(|stored| stored.status == "pending")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let pending = pending.expect("pending usage should be recorded before stream headers arrive");
    assert_eq!(pending.status, "pending");
    assert!(pending.request_headers.is_none());
    assert!(!pending
        .request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert!(pending.provider_request_headers.is_none());
    assert!(!pending
        .provider_request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert!(pending.response_headers.is_none());
    assert!(pending.client_response_headers.is_none());

    allow_execution_response.notify_one();

    let (status, _body) = request_task.await.expect("request task should join");
    assert_eq!(status, StatusCode::OK);
}
