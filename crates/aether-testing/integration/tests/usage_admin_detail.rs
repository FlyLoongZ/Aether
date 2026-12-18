//! Admin usage-detail integration scenarios migrated out of the gateway crate.
//!
//! These scenarios assert that the admin usage detail contract surfaces the
//! captured bodies according to the configured request record level. They live
//! in their own test target because they must set the gateway's JWT secret in
//! the test process to authenticate through the real admin access-token path.

use std::sync::{Arc, Mutex};

use aether_contracts::headers::TRACE_ID_HEADER;
use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus,
};
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_data_memory::usage::InMemoryUsageReadRepository;
use aether_gateway::{build_router_with_state, AppState, UsageRuntimeConfig};
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::any;
use axum::Router;
use http::header::HeaderValue;
use serde_json::json;

use aether_integration_tests::support::usage_support::{
    admin_user_repository, hash_api_key, load_admin_usage_capture_detail,
    sample_local_openai_auth_snapshot, sample_local_openai_candidate_row,
    sample_local_openai_endpoint, sample_local_openai_key, sample_local_openai_provider,
    strip_sse_keepalive_comments, wait_for_usage_status,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_strips_request_and_response_bodies_when_request_record_level_is_base() {
    gateway_honors_request_record_level_impl("base").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_full_request_record_level_preserves_sync_bodies_in_admin_detail() {
    gateway_honors_request_record_level_impl("full").await;
}

async fn gateway_honors_request_record_level_impl(record_level: &str) {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-local-report-sync-base")),
        sample_local_openai_auth_snapshot(
            "api-key-openai-usage-local-base-1",
            "user-openai-usage-local-base-1",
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
        .with_sync_execution_result_for_testkit(json!({
            "request_id": "trace-openai-chat-local-report-sync-base-123",
            "status_code": 200,
            "headers": {
                "content-type": "application/json"
            },
            "body": {
                "json_body": {
                    "id": "chatcmpl-local-report-sync-base-123",
                    "object": "chat.completion",
                    "model": "gpt-5-upstream",
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": "body should not be persisted"
                        }
                    }],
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
        .with_data_state_for_testkit(
            GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                Arc::clone(&usage_repository),
                DEVELOPMENT_ENCRYPTION_KEY,
            )
            .with_system_config_values_for_tests([(
                "request_record_level".to_string(),
                json!(record_level),
            )])
            .with_user_reader(admin_user_repository()),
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
            "Bearer sk-client-openai-local-report-sync-base",
        )
        .header(
            TRACE_ID_HEADER,
            "trace-openai-chat-local-report-sync-base-123",
        )
        .body(
            serde_json::to_string(&json!({
                "model": "gpt-5",
                "messages": [{
                    "role": "user",
                    "content": "request body should not be persisted"
                }]
            }))
            .expect("request should encode"),
        )
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let body_json: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(body_json["model"], "gpt-5-upstream");

    let stored_usage = wait_for_usage_status(
        usage_repository.as_ref(),
        "trace-openai-chat-local-report-sync-base-123",
        "completed",
    )
    .await;
    assert_eq!(stored_usage.status, "completed");
    assert_eq!(stored_usage.total_tokens, 5);
    assert_eq!(stored_usage.response_time_ms, Some(25));
    let detail = load_admin_usage_capture_detail(&gateway_url, &stored_usage.id, true).await;
    let shallow = load_admin_usage_capture_detail(&gateway_url, &stored_usage.id, false).await;
    for field in [
        "request_body",
        "provider_request_body",
        "response_body",
        "client_response_body",
    ] {
        assert!(shallow[field].is_null());
        let expected_captured = record_level == "full" && field != "client_response_body";
        assert_eq!(
            shallow[format!("has_{field}")],
            expected_captured,
            "availability for {field}"
        );
        if expected_captured {
            assert!(!detail[field].is_null(), "full should expose {field}");
        } else {
            assert!(
                detail[field].is_null(),
                "uncaptured {field} must remain absent"
            );
        }
    }
    if record_level == "full" {
        assert_eq!(
            detail["request_body"]["messages"][0]["content"],
            "request body should not be persisted"
        );
        assert_eq!(detail["provider_request_body"]["model"], "gpt-5-upstream");
        assert_eq!(detail["response_body"], body_json);
        assert!(detail["client_response_body"].is_null());
    }

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-openai-chat-local-report-sync-base-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_local_openai_chat_stream_report_with_local_reporting_when_usage_runtime_enabled(
) {
    gateway_handles_local_openai_chat_stream_report_with_local_reporting_when_usage_runtime_enabled_impl("basic").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_full_request_record_level_preserves_stream_bodies_in_admin_detail() {
    gateway_handles_local_openai_chat_stream_report_with_local_reporting_when_usage_runtime_enabled_impl("full").await;
}

async fn gateway_handles_local_openai_chat_stream_report_with_local_reporting_when_usage_runtime_enabled_impl(
    record_level: &str,
) {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());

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
        Some(hash_api_key("sk-client-openai-local-report-stream")),
        sample_local_openai_auth_snapshot(
            "api-key-openai-usage-local-1",
            "user-openai-usage-local-1",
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
    let _upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_stream_override_for_testkit(move |_request| {
            let frames = concat!(
                "{\"type\":\"headers\",\"payload\":{\"kind\":\"headers\",\"status_code\":200,\"headers\":{\"content-type\":\"text/event-stream\"}}}\n",
                "{\"type\":\"data\",\"payload\":{\"kind\":\"data\",\"text\":\"data: {\\\"id\\\":\\\"chatcmpl-local-report-stream-123\\\",\\\"choices\\\":[{\\\"index\\\":0,\\\"delta\\\":{\\\"content\\\":\\\"hello\\\"}}],\\\"usage\\\":{\\\"input_tokens\\\":2,\\\"output_tokens\\\":4,\\\"total_tokens\\\":6}}\\n\\n\"}}\n",
                "{\"type\":\"data\",\"payload\":{\"kind\":\"data\",\"text\":\"data: [DONE]\\n\\n\"}}\n",
                "{\"type\":\"telemetry\",\"payload\":{\"kind\":\"telemetry\",\"telemetry\":{\"elapsed_ms\":31,\"ttfb_ms\":11}}}\n",
                "{\"type\":\"eof\",\"payload\":{\"kind\":\"eof\"}}\n"
            );
            let mut response = Response::builder()
                .status(StatusCode::OK)
                .body(Body::from(frames))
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
            Arc::clone(&usage_repository),
            DEVELOPMENT_ENCRYPTION_KEY,
        )
        .with_system_config_values_for_tests([("request_record_level".to_string(), json!(record_level))])
        .with_user_reader(admin_user_repository()),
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
            "Bearer sk-client-openai-local-report-stream",
        )
        .header(TRACE_ID_HEADER, "trace-openai-chat-local-report-stream-123")
        .body("{\"model\":\"gpt-5\",\"messages\":[],\"stream\":true}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let body_text =
        strip_sse_keepalive_comments(&response.text().await.expect("stream body should read"));
    assert_eq!(
        body_text,
        "data: {\"id\":\"chatcmpl-local-report-stream-123\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hello\"}}],\"usage\":{\"input_tokens\":2,\"output_tokens\":4,\"total_tokens\":6}}\n\ndata: [DONE]\n\n"
    );

    let stored_usage = wait_for_usage_status(
        usage_repository.as_ref(),
        "trace-openai-chat-local-report-stream-123",
        "completed",
    )
    .await;
    assert_eq!(stored_usage.status, "completed");
    assert_eq!(stored_usage.total_tokens, 6);
    assert!(stored_usage.first_byte_time_ms.is_some());
    assert!(stored_usage.response_time_ms >= stored_usage.first_byte_time_ms);
    assert!(stored_usage.is_stream);

    let detail = load_admin_usage_capture_detail(&gateway_url, &stored_usage.id, true).await;
    for field in [
        "request_body",
        "provider_request_body",
        "response_body",
        "client_response_body",
    ] {
        if record_level == "full" {
            assert!(
                !detail[field].is_null(),
                "full stream should expose {field}"
            );
        } else {
            assert!(
                detail[field].is_null(),
                "basic stream must not persist {field}"
            );
        }
    }
    if record_level == "full" {
        assert!(detail["response_body"].to_string().contains("hello"));
        assert!(detail["client_response_body"].to_string().contains("hello"));
    }

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-openai-chat-local-report-stream-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}
