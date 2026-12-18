//! Usage local-report integration scenarios migrated out of the gateway crate.
//!
//! These drive the real gateway router with scripted sync/stream execution
//! runtimes and assert the usage rows, candidate traces and body-capture ledger
//! the local (non-proxy) reporting path writes.

use std::sync::{Arc, Mutex};

use aether_contracts::headers::{LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER, TRACE_ID_HEADER};
use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus,
};
use aether_data_contracts::repository::usage::{
    UsageBodyCaptureState, UsageBodyField, UsageReadRepository,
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
    claude_cli_auth_snapshot, claude_cli_candidate_row, claude_cli_endpoint, claude_cli_key,
    claude_cli_provider, deep_nested_metadata, hash_api_key, sample_local_openai_auth_snapshot,
    sample_local_openai_candidate_row, sample_local_openai_endpoint, sample_local_openai_key,
    sample_local_openai_provider, wait_for_usage_status,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_local_openai_chat_sync_report_with_local_reporting_when_usage_runtime_enabled(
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
        Some(hash_api_key("sk-client-openai-local-report-sync")),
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
        .with_sync_execution_result_for_testkit(json!({
            "request_id": "trace-openai-chat-local-report-sync-123",
            "status_code": 200,
            "headers": {
                "content-type": "application/json"
            },
            "body": {
                "json_body": {
                    "id": "chatcmpl-local-report-sync-123",
                    "object": "chat.completion",
                    "model": "gpt-5-upstream",
                    "choices": [],
                    "usage": {
                        "prompt_tokens": 2,
                        "completion_tokens": 3,
                        "total_tokens": 5
                    }
                }
            },
            "telemetry": {
                "ttfb_ms": 10,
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
            "Bearer sk-client-openai-local-report-sync",
        )
        .header(TRACE_ID_HEADER, "trace-openai-chat-local-report-sync-123")
        .body("{\"model\":\"gpt-5\",\"messages\":[]}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let body_json: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(body_json["model"], "gpt-5-upstream");

    let stored_usage = wait_for_usage_status(
        usage_repository.as_ref(),
        "trace-openai-chat-local-report-sync-123",
        "completed",
    )
    .await;
    assert_eq!(stored_usage.status, "completed");
    assert_eq!(stored_usage.total_tokens, 5);
    assert_eq!(stored_usage.response_time_ms, Some(25));
    let end_to_end_time_ms = stored_usage
        .request_metadata
        .as_ref()
        .and_then(|metadata| metadata.get("end_to_end_time_ms"))
        .and_then(serde_json::Value::as_u64)
        .expect("end-to-end latency should be persisted separately");
    let end_to_end_first_byte_time_ms = stored_usage
        .request_metadata
        .as_ref()
        .and_then(|metadata| metadata.get("end_to_end_first_byte_time_ms"))
        .and_then(serde_json::Value::as_u64)
        .expect("end-to-end first-byte latency should be persisted separately");
    assert!(end_to_end_first_byte_time_ms <= end_to_end_time_ms);

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-openai-chat-local-report-sync-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Success);

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_truncates_deep_request_echo_for_local_openai_chat_sync_usage() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-local-report-sync-deep")),
        sample_local_openai_auth_snapshot(
            "api-key-openai-usage-local-deep-1",
            "user-openai-usage-local-deep-1",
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
            "request_id": "trace-openai-chat-local-report-sync-deep-123",
            "status_code": 200,
            "headers": {
                "content-type": "application/json"
            },
            "body": {
                "json_body": {
                    "id": "chatcmpl-local-report-sync-deep-123",
                    "object": "chat.completion",
                    "model": "gpt-5-upstream",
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
        .with_data_state_for_testkit(
                GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                    auth_repository,
                    candidate_selection_repository,
                    provider_catalog_repository,
                    Arc::clone(&request_candidate_repository),
                    Arc::clone(&usage_repository),
                    DEVELOPMENT_ENCRYPTION_KEY,
                ).with_system_config_values_for_tests([("request_record_level".to_string(), json!("full"))]),
            )
            .with_usage_runtime_for_testkit(UsageRuntimeConfig {
                enabled: true,
                ..UsageRuntimeConfig::default()
            });
    let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");
    let gateway_url = gateway.base_url().to_string();

    let request_body = serde_json::to_string(&json!({
        "model": "gpt-5",
        "messages": [{
            "role": "user",
            "content": "x".repeat(128 * 1024)
        }],
        "metadata": deep_nested_metadata(96)
    }))
    .expect("request should encode");

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-local-report-sync-deep",
        )
        .header(
            TRACE_ID_HEADER,
            "trace-openai-chat-local-report-sync-deep-123",
        )
        .body(request_body)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);

    let mut stored_usage = None;
    for _ in 0..50 {
        stored_usage = usage_repository
            .find_by_request_id("trace-openai-chat-local-report-sync-deep-123")
            .await
            .expect("usage lookup should succeed");
        if stored_usage
            .as_ref()
            .is_some_and(|usage| usage.status == "completed")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let stored_usage = stored_usage.expect("usage should be recorded");
    assert_eq!(stored_usage.status, "completed");
    assert_eq!(stored_usage.total_tokens, 5);
    let request_body = stored_usage
        .body_value(UsageBodyField::RequestBody)
        .expect("request body should be captured");
    assert_eq!(
        request_body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .len(),
        128 * 1024
    );
    assert!(
        request_body["metadata"]["child"]["child"]["child"]["child"]["child"]
            .get("depth")
            .is_some()
    );
    assert_eq!(
        stored_usage.body_state(UsageBodyField::RequestBody),
        Some(UsageBodyCaptureState::Inline)
    );
    assert_eq!(
        stored_usage.request_headers.as_ref().unwrap()["authorization"],
        "Bearer sk-client-openai-local-report-sync-deep"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_ignores_legacy_max_request_body_size_for_local_openai_chat_sync_usage() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key(
            "sk-client-openai-local-report-sync-request-limit",
        )),
        sample_local_openai_auth_snapshot(
            "api-key-openai-usage-local-request-limit-1",
            "user-openai-usage-local-request-limit-1",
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
            "request_id": "trace-openai-chat-local-report-sync-request-limit-123",
            "status_code": 200,
            "headers": {
                "content-type": "application/json"
            },
            "body": {
                "json_body": {
                    "id": "chatcmpl-local-report-sync-request-limit-123",
                    "object": "chat.completion",
                    "model": "gpt-5-upstream",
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
        .with_data_state_for_testkit(
            GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                auth_repository,
                candidate_selection_repository,
                provider_catalog_repository,
                Arc::clone(&request_candidate_repository),
                Arc::clone(&usage_repository),
                DEVELOPMENT_ENCRYPTION_KEY,
            )
            .with_system_config_values_for_tests([
                ("max_request_body_size".to_string(), json!(128)),
                ("request_record_level".to_string(), json!("full")),
            ]),
        )
        .with_usage_runtime_for_testkit(UsageRuntimeConfig {
            enabled: true,
            ..UsageRuntimeConfig::default()
        });
    let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
        .await
        .expect("gateway should start");
    let gateway_url = gateway.base_url().to_string();

    let request_body = serde_json::to_string(&json!({
        "model": "gpt-5",
        "messages": [{
            "role": "user",
            "content": "x".repeat(2048)
        }]
    }))
    .expect("request should encode");

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-local-report-sync-request-limit",
        )
        .header(
            TRACE_ID_HEADER,
            "trace-openai-chat-local-report-sync-request-limit-123",
        )
        .body(request_body)
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);

    let stored_usage = wait_for_usage_status(
        usage_repository.as_ref(),
        "trace-openai-chat-local-report-sync-request-limit-123",
        "completed",
    )
    .await;
    assert_eq!(stored_usage.total_tokens, 5);
    assert!(
        stored_usage
            .body_value(UsageBodyField::RequestBody)
            .unwrap()["messages"][0]["content"]
            .as_str()
            .unwrap()
            .len()
            > 128
    );
    assert_eq!(
        stored_usage.body_state(UsageBodyField::RequestBody),
        Some(UsageBodyCaptureState::Inline)
    );
    assert!(
        stored_usage
            .body_value(UsageBodyField::ProviderRequestBody)
            .unwrap()["messages"][0]["content"]
            .as_str()
            .unwrap()
            .len()
            > 128
    );
    assert_eq!(
        stored_usage.body_state(UsageBodyField::ProviderRequestBody),
        Some(UsageBodyCaptureState::Inline)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_records_failed_usage_when_all_local_openai_chat_candidates_exhaust_after_retryable_sync_failure(
) {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-local-report-sync-failure")),
        sample_local_openai_auth_snapshot(
            "api-key-openai-usage-local-failure-1",
            "user-openai-usage-local-failure-1",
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
        .with_execution_runtime_sync_override_for_testkit(|plan| {
            Ok(aether_contracts::ExecutionResult {
                request_id: plan.request_id.clone(),
                candidate_id: plan.candidate_id.clone(),
                status_code: 503,
                headers: std::collections::BTreeMap::from([(
                    "content-type".to_string(),
                    "application/json".to_string(),
                )]),
                response_observation: None,
                body: Some(aether_contracts::ResponseBody {
                    json_body: Some(json!({
                        "error": {
                            "message": "primary unavailable"
                        }
                    })),
                    body_bytes_b64: None,
                }),
                telemetry: Some(aether_contracts::ExecutionTelemetry {
                    ttfb_ms: None,
                    elapsed_ms: Some(25),
                    upstream_bytes: None,
                }),
                error: None,
            })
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
    let gateway_url = gateway.base_url();

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-local-report-sync-failure",
        )
        .header(
            TRACE_ID_HEADER,
            "trace-openai-chat-local-report-sync-failure-123",
        )
        .body("{\"model\":\"gpt-5\",\"messages\":[]}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body_json: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(body_json["error"]["message"], "primary unavailable");

    let stored_usage = wait_for_usage_status(
        usage_repository.as_ref(),
        "trace-openai-chat-local-report-sync-failure-123",
        "failed",
    )
    .await;
    assert_eq!(stored_usage.status, "failed");
    assert_eq!(stored_usage.billing_status, "void");
    assert_eq!(stored_usage.status_code, Some(503));
    assert_eq!(stored_usage.error_category.as_deref(), Some("server_error"));
    assert_eq!(
        stored_usage.user_id.as_deref(),
        Some("user-openai-usage-local-failure-1")
    );
    assert_eq!(stored_usage.provider_name, "openai");
    assert_eq!(stored_usage.model, "gpt-5");
    assert_eq!(stored_usage.api_format.as_deref(), Some("openai:chat"));
    assert_eq!(
        stored_usage.request_id,
        "trace-openai-chat-local-report-sync-failure-123"
    );
    assert!(!stored_usage
        .response_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert_eq!(
        stored_usage.body_state(UsageBodyField::ResponseBody),
        Some(UsageBodyCaptureState::Disabled)
    );
    assert!(!stored_usage
        .client_response_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert_eq!(
        stored_usage.body_state(UsageBodyField::ClientResponseBody),
        Some(UsageBodyCaptureState::Disabled)
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-openai-chat-local-report-sync-failure-123")
        .await
        .expect("request candidate trace should read");
    // The only candidate is the sticky first key: the default policy retries
    // it once on the same key before the request is exhausted.
    assert_eq!(stored_candidates.len(), 2);
    for candidate in &stored_candidates {
        assert_eq!(candidate.status, RequestCandidateStatus::Failed);
        assert_eq!(candidate.status_code, Some(503));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_records_failed_usage_when_sync_runtime_transport_is_unavailable_without_plan_fallback(
) {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let execution_hits = Arc::new(Mutex::new(0usize));
    let execution_hits_clone = Arc::clone(&execution_hits);

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-local-transport-unavailable")),
        sample_local_openai_auth_snapshot(
            "api-key-openai-usage-local-transport-unavailable-1",
            "user-openai-usage-local-transport-unavailable-1",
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
        .with_execution_runtime_sync_override_for_testkit(move |_plan| {
            *execution_hits_clone.lock().expect("mutex should lock") += 1;
            std::thread::sleep(std::time::Duration::from_millis(5));
            Err("simulated transport unavailable".to_string())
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
    let gateway_url = gateway.base_url();

    let response = reqwest::Client::new()
        .post(format!("{gateway_url}/v1/chat/completions"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-openai-local-transport-unavailable",
        )
        .header(
            TRACE_ID_HEADER,
            "trace-openai-chat-local-transport-unavailable-123",
        )
        .body("{\"model\":\"gpt-5\",\"messages\":[]}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    // The sticky first key is retried once on the same key before exhaustion.
    assert_eq!(*execution_hits.lock().expect("mutex should lock"), 2);

    let stored_usage = wait_for_usage_status(
        usage_repository.as_ref(),
        "trace-openai-chat-local-transport-unavailable-123",
        "failed",
    )
    .await;
    assert_eq!(stored_usage.status, "failed");
    assert_eq!(stored_usage.billing_status, "void");
    assert_eq!(stored_usage.status_code, Some(503));
    assert!(!stored_usage
        .response_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert_eq!(
        stored_usage.body_state(UsageBodyField::ResponseBody),
        Some(UsageBodyCaptureState::Disabled)
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-openai-chat-local-transport-unavailable-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 2);
    for candidate in &stored_candidates {
        assert_eq!(candidate.status, RequestCandidateStatus::Failed);
        assert!(candidate.latency_ms.is_some_and(|value| value >= 5));
        assert_eq!(
            candidate.error_type.as_deref(),
            Some("execution_runtime_unavailable")
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_transport_error_policy_stops_or_retries_candidates_end_to_end() {
    async fn run_case(stop_on_transport_errors: bool) -> (StatusCode, usize, Vec<Option<u16>>) {
        let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
        let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
        let execution_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let execution_hits_for_override = Arc::clone(&execution_hits);

        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-client-transport-policy")),
            sample_local_openai_auth_snapshot("api-key-transport-policy", "user-transport-policy"),
        )]));
        let mut second_candidate = sample_local_openai_candidate_row();
        second_candidate.key_id = "key-openai-usage-local-2".to_string();
        second_candidate.key_name = "secondary".to_string();
        second_candidate.key_internal_priority -= 1;
        let candidate_selection_repository =
            Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
                sample_local_openai_candidate_row(),
                second_candidate,
            ]));

        let mut provider = sample_local_openai_provider();
        provider.config = stop_on_transport_errors.then(|| {
            json!({
                "failover_rules": {
                    "stop_on_transport_errors": true,
                }
            })
        });
        let mut second_key = sample_local_openai_key();
        second_key.id = "key-openai-usage-local-2".to_string();
        second_key.name = "secondary".to_string();
        second_key.encrypted_api_key = Some(aether_gateway_fixtures::seal_catalog_api_key(
            "provider-openai-usage-local-1",
            "key-openai-usage-local-2",
            "sk-upstream-openai",
        ));
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![provider],
            vec![sample_local_openai_endpoint()],
            vec![sample_local_openai_key(), second_key],
        ));

        let gateway_state = AppState::new()
            .expect("gateway should build")
            .with_execution_runtime_sync_override_for_testkit(move |plan| {
                let hit = execution_hits_for_override
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if hit == 0 {
                    return Err("simulated transport unavailable".to_string());
                }
                Ok(aether_contracts::ExecutionResult {
                    request_id: plan.request_id.clone(),
                    candidate_id: plan.candidate_id.clone(),
                    status_code: 200,
                    headers: std::collections::BTreeMap::from([(
                        "content-type".to_string(),
                        "application/json".to_string(),
                    )]),
                    response_observation: None,
                    body: Some(aether_contracts::ResponseBody {
                        json_body: Some(json!({
                            "id": "chatcmpl-transport-policy",
                            "choices": [{"message": {"role": "assistant", "content": "ok"}}]
                        })),
                        body_bytes_b64: None,
                    }),
                    telemetry: Some(aether_contracts::ExecutionTelemetry {
                        ttfb_ms: Some(1),
                        elapsed_ms: Some(1),
                        upstream_bytes: None,
                    }),
                    error: None,
                })
            })
            .with_data_state_for_testkit(
                GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                    auth_repository,
                    candidate_selection_repository,
                    provider_catalog_repository,
                    Arc::clone(&request_candidate_repository),
                    usage_repository,
                    DEVELOPMENT_ENCRYPTION_KEY,
                ),
            );
        let gateway = SpawnedServer::start(build_router_with_state(gateway_state))
            .await
            .expect("gateway should start");
        let gateway_url = gateway.base_url();
        let trace_id = if stop_on_transport_errors {
            "trace-transport-policy-stop"
        } else {
            "trace-transport-policy-retry"
        };
        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/chat/completions"))
            .header(http::header::CONTENT_TYPE, "application/json")
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-client-transport-policy",
            )
            .header(TRACE_ID_HEADER, trace_id)
            .body("{\"model\":\"gpt-5\",\"messages\":[]}")
            .send()
            .await
            .expect("request should succeed");
        let candidates = request_candidate_repository
            .list_by_request_id(trace_id)
            .await
            .expect("request candidates should read");
        (
            response.status(),
            execution_hits.load(std::sync::atomic::Ordering::SeqCst),
            candidates
                .into_iter()
                .filter(|candidate| candidate.status == RequestCandidateStatus::Failed)
                .map(|candidate| candidate.status_code)
                .collect(),
        )
    }

    let (retry_status, retry_hits, retry_failure_statuses) = run_case(false).await;
    assert_eq!(retry_status, StatusCode::OK);
    assert!(retry_hits >= 2);
    assert_eq!(retry_failure_statuses.first(), Some(&None));

    let (stop_status, stop_hits, stop_failure_statuses) = run_case(true).await;
    assert_eq!(stop_status, StatusCode::BAD_GATEWAY);
    assert_eq!(stop_hits, 1);
    assert_eq!(stop_failure_statuses, vec![None]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_records_failed_usage_for_claude_runtime_miss_without_execution_exhaustion() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());

    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new().route(
        "/v1/messages",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-claude-runtime-miss-usage")),
        aether_gateway_fixtures::sample_auth_snapshot_claude(
            "api-key-claude-runtime-miss-usage-1",
            "user-claude-runtime-miss-usage-1",
        ),
    )]));
    let candidate_selection_repository = Arc::new(
        InMemoryMinimalCandidateSelectionReadRepository::seed(vec![]),
    );
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![],
        vec![],
        vec![],
    ));
    let _upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_unavailable_execution_runtime_for_testkit()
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
        .post(format!("{gateway_url}/v1/messages?beta=true"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header("x-api-key", "sk-client-claude-runtime-miss-usage")
        .header("anthropic-version", "2023-06-01")
        .header(TRACE_ID_HEADER, "trace-claude-runtime-miss-usage-123")
        .body("{\"model\":\"claude-sonnet-4-5\",\"messages\":[]}")
        .send()
        .await
        .expect("request should complete");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        response
            .headers()
            .get(LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER)
            .and_then(|value| value.to_str().ok()),
        Some("candidate_list_empty")
    );
    let body_json: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(body_json["type"], "error");
    assert_eq!(body_json["error"]["type"], "overloaded_error");
    assert_eq!(
        body_json["error"]["message"],
        "没有可用提供商支持模型 claude-sonnet-4-5 的同步请求"
    );

    let stored_usage = wait_for_usage_status(
        usage_repository.as_ref(),
        "trace-claude-runtime-miss-usage-123",
        "failed",
    )
    .await;
    assert_eq!(stored_usage.status, "failed");
    assert_eq!(stored_usage.billing_status, "void");
    assert_eq!(stored_usage.status_code, Some(503));
    assert_eq!(stored_usage.error_category.as_deref(), Some("server_error"));
    assert_eq!(
        stored_usage.user_id.as_deref(),
        Some("user-claude-runtime-miss-usage-1")
    );
    assert_eq!(stored_usage.provider_name, "unknown");
    assert_eq!(stored_usage.model, "claude-sonnet-4-5");
    assert_eq!(stored_usage.api_format.as_deref(), Some("claude:messages"));
    assert_eq!(
        stored_usage.routing_execution_path(),
        Some("local_execution_runtime_miss")
    );
    assert_eq!(
        stored_usage.routing_local_execution_runtime_miss_reason(),
        Some("candidate_list_empty")
    );
    assert_eq!(stored_usage.routing_route_family(), Some("claude"));
    assert_eq!(stored_usage.routing_route_kind(), Some("messages"));
    assert_eq!(
        stored_usage
            .request_metadata
            .as_ref()
            .and_then(|value| value.get("trace_id"))
            .and_then(|value| value.as_str()),
        Some("trace-claude-runtime-miss-usage-123")
    );
    assert!(!stored_usage
        .client_response_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert_eq!(
        stored_usage.body_state(UsageBodyField::ClientResponseBody),
        Some(UsageBodyCaptureState::Disabled)
    );
    assert!(stored_usage.error_message.is_none());

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-claude-runtime-miss-usage-123")
        .await
        .expect("request candidate trace should read");
    assert!(stored_candidates.is_empty());

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_ignores_legacy_max_response_body_size_for_stream_usage() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key(
            "sk-client-openai-local-report-stream-truncated",
        )),
        sample_local_openai_auth_snapshot(
            "api-key-openai-usage-local-stream-truncated-1",
            "user-openai-usage-local-stream-truncated-1",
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
            let delta_chunk = format!(
                "data: {{\"id\":\"chatcmpl-local-report-stream-truncated-123\",\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"{}\"}}}}]}}\n\n",
                "x".repeat(2048)
            );
            let summary = json!({
                "standardized_usage": {
                    "input_tokens": 2,
                    "output_tokens": 4,
                    "cache_creation_tokens": 0,
                    "cache_creation_ephemeral_5m_tokens": 0,
                    "cache_creation_ephemeral_1h_tokens": 0,
                    "cache_read_tokens": 0,
                    "reasoning_tokens": 0,
                    "cache_storage_token_hours": 0.0,
                    "request_count": 1,
                    "dimensions": {}
                },
                "finish_reason": "stop",
                "response_id": "chatcmpl-local-report-stream-truncated-123",
                "model": "gpt-5-upstream",
                "observed_finish": true
            });
            let frames = [
                json!({
                    "type": "headers",
                    "payload": {
                        "kind": "headers",
                        "status_code": 200,
                        "headers": {"content-type": "text/event-stream"}
                    }
                }),
                json!({
                    "type": "data",
                    "payload": {"kind": "data", "text": delta_chunk}
                }),
                json!({
                    "type": "data",
                    "payload": {"kind": "data", "text": "data: [DONE]\\n\\n"}
                }),
                json!({
                    "type": "telemetry",
                    "payload": {
                        "kind": "telemetry",
                        "telemetry": {"elapsed_ms": 31, "ttfb_ms": 11}
                    }
                }),
                json!({
                    "type": "eof",
                    "payload": {"kind": "eof", "summary": summary}
                }),
            ]
            .into_iter()
            .map(|frame| serde_json::to_string(&frame).expect("frame should encode"))
            .collect::<Vec<_>>()
            .join("\n")
                + "\n";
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
            .with_system_config_values_for_tests([
                ("max_response_body_size".to_string(), json!(128)),
                ("request_record_level".to_string(), json!("full")),
            ]),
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
            "Bearer sk-client-openai-local-report-stream-truncated",
        )
        .header(
            TRACE_ID_HEADER,
            "trace-openai-chat-local-report-stream-truncated-123",
        )
        .body("{\"model\":\"gpt-5\",\"messages\":[],\"stream\":true}")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let body_text = response.text().await.expect("stream body should read");
    assert!(body_text.contains("chatcmpl-local-report-stream-truncated-123"));

    let stored_usage = wait_for_usage_status(
        usage_repository.as_ref(),
        "trace-openai-chat-local-report-stream-truncated-123",
        "completed",
    )
    .await;
    assert_eq!(stored_usage.total_tokens, 6);
    assert!(
        stored_usage
            .body(UsageBodyField::ResponseBody)
            .and_then(|body| body.bytes())
            .map(<[u8]>::len)
            .unwrap_or_default()
            > 128
    );
    assert_eq!(
        stored_usage.body_state(UsageBodyField::ResponseBody),
        Some(UsageBodyCaptureState::Inline)
    );
    assert!(
        stored_usage
            .body(UsageBodyField::ClientResponseBody)
            .and_then(|body| body.bytes())
            .map(<[u8]>::len)
            .unwrap_or_default()
            > 128
    );
    assert_eq!(
        stored_usage.body_state(UsageBodyField::ClientResponseBody),
        Some(UsageBodyCaptureState::Inline)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_records_failed_usage_when_all_local_claude_cli_candidates_are_skipped() {
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let public_hits = Arc::new(Mutex::new(0usize));
    let public_hits_clone = Arc::clone(&public_hits);

    let upstream = Router::new().route(
        "/v1/messages",
        any(move |_request: Request| {
            let public_hits_inner = Arc::clone(&public_hits_clone);
            async move {
                *public_hits_inner.lock().expect("mutex should lock") += 1;
                (StatusCode::IM_A_TEAPOT, Body::from("public-route-hit"))
            }
        }),
    );

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-claude-cli-usage-local-miss")),
        claude_cli_auth_snapshot(
            "api-key-claude-cli-usage-local-miss-1",
            "user-claude-cli-usage-local-miss-1",
        ),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            claude_cli_candidate_row("usage-local-miss-1"),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![claude_cli_provider("usage-local-miss-1")],
        vec![claude_cli_endpoint("usage-local-miss-1")],
        vec![claude_cli_key(
            "usage-local-miss-1",
            "sk-upstream-openai-cli-usage-local-miss",
        )],
    ));
    let _upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");
    let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_unavailable_execution_runtime_for_testkit()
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
        .post(format!("{gateway_url}/v1/messages?beta=true"))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header(http::header::USER_AGENT, "Claude-Code/2.1.0")
        .header(
            http::header::AUTHORIZATION,
            "Bearer sk-client-claude-cli-usage-local-miss",
        )
        .header(TRACE_ID_HEADER, "trace-claude-cli-usage-local-miss-123")
        .body("{\"model\":\"gpt-5.4\",\"messages\":[]}")
        .send()
        .await
        .expect("request should complete");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        response
            .headers()
            .get(LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER)
            .and_then(|value| value.to_str().ok()),
        Some("all_candidates_skipped")
    );
    let body_json: serde_json::Value = response.json().await.expect("body should parse");
    assert_eq!(body_json["type"], "error");
    assert_eq!(body_json["error"]["type"], "overloaded_error");
    assert_eq!(
        body_json["error"]["message"],
        "没有可用提供商支持模型 gpt-5.4 的同步请求"
    );

    let stored_usage = wait_for_usage_status(
        usage_repository.as_ref(),
        "trace-claude-cli-usage-local-miss-123",
        "failed",
    )
    .await;
    assert_eq!(stored_usage.status, "failed");
    assert_eq!(stored_usage.billing_status, "void");
    assert_eq!(stored_usage.status_code, Some(503));
    assert_eq!(stored_usage.error_category.as_deref(), Some("server_error"));
    assert_eq!(
        stored_usage.user_id.as_deref(),
        Some("user-claude-cli-usage-local-miss-1")
    );
    assert_eq!(stored_usage.provider_name, "RightCode");
    assert_eq!(stored_usage.model, "gpt-5.4");
    assert_eq!(stored_usage.api_format.as_deref(), Some("claude:messages"));
    assert_eq!(
        stored_usage.endpoint_api_format.as_deref(),
        Some("openai:responses")
    );
    assert_eq!(stored_usage.routing_key_name(), Some("codex"));
    assert_eq!(stored_usage.routing_planner_kind(), Some("claude_cli_sync"));
    assert_eq!(stored_usage.routing_route_family(), Some("claude"));
    assert_eq!(stored_usage.routing_route_kind(), Some("messages"));
    assert_eq!(
        stored_usage.routing_execution_path(),
        Some("local_execution_runtime_miss")
    );
    assert_eq!(
        stored_usage.routing_local_execution_runtime_miss_reason(),
        Some("all_candidates_skipped")
    );
    assert!(stored_usage.error_message.is_none());
    assert_eq!(
        stored_usage.request_headers.as_ref().unwrap()["authorization"],
        "Bearer sk-client-claude-cli-usage-local-miss"
    );
    assert!(!stored_usage
        .request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert_eq!(
        stored_usage.body_state(UsageBodyField::RequestBody),
        Some(UsageBodyCaptureState::Disabled)
    );
    assert!(!stored_usage
        .provider_request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert_eq!(
        stored_usage
            .request_metadata
            .as_ref()
            .and_then(|value| value.get("trace_id"))
            .and_then(|value| value.as_str()),
        Some("trace-claude-cli-usage-local-miss-123")
    );

    let stored_candidates = request_candidate_repository
        .list_by_request_id("trace-claude-cli-usage-local-miss-123")
        .await
        .expect("request candidate trace should read");
    assert_eq!(stored_candidates.len(), 1);
    assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Skipped);
    assert_eq!(
        stored_candidates[0].skip_reason.as_deref(),
        Some("format_conversion_disabled")
    );
    assert_eq!(
        stored_usage.routing_candidate_id(),
        Some(stored_candidates[0].id.as_str())
    );
    assert_eq!(
        stored_usage.routing_candidate_skip_reason(),
        Some("format_conversion_disabled")
    );
    assert_eq!(*public_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_keeps_failed_usage_request_capture_lightweight_for_large_local_claude_cli_runtime_miss(
) {
    async move {
        let usage_repository = Arc::new(InMemoryUsageReadRepository::default());
        let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
        let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
            Some(hash_api_key("sk-client-claude-cli-usage-local-miss-large")),
            claude_cli_auth_snapshot(
                "api-key-claude-cli-usage-local-miss-large-1",
                "user-claude-cli-usage-local-miss-large-1",
            ),
        )]));
        let candidate_selection_repository =
            Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
                claude_cli_candidate_row("usage-local-miss-large-1"),
            ]));
        let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
            vec![claude_cli_provider("usage-local-miss-large-1")],
            vec![claude_cli_endpoint("usage-local-miss-large-1")],
            vec![claude_cli_key("usage-local-miss-large-1", "sk-upstream-openai-cli-usage-local-miss-large")],
        ));
        let gateway_state = AppState::new()
        .expect("gateway should build")
        .with_unavailable_execution_runtime_for_testkit()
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

        let request_body = serde_json::to_string(&json!({
            "model": "gpt-5.4",
            "messages": [{
                "role": "user",
                "content": "x".repeat(128 * 1024)
            }],
            "metadata": deep_nested_metadata(96)
        }))
        .expect("request should encode");

        let response = reqwest::Client::new()
            .post(format!("{gateway_url}/v1/messages?beta=true"))
            .header(http::header::CONTENT_TYPE, "application/json")
            .header(http::header::USER_AGENT, "Claude-Code/2.1.0")
            .header(
                http::header::AUTHORIZATION,
                "Bearer sk-client-claude-cli-usage-local-miss-large",
            )
            .header(
                TRACE_ID_HEADER,
                "trace-claude-cli-usage-local-miss-large-123",
            )
            .body(request_body)
            .send()
            .await
            .expect("request should complete");

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response
                .headers()
                .get(LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER)
                .and_then(|value| value.to_str().ok()),
            Some("all_candidates_skipped")
        );

        let stored_usage = wait_for_usage_status(
            usage_repository.as_ref(),
            "trace-claude-cli-usage-local-miss-large-123",
            "failed",
        )
        .await;
        assert_eq!(stored_usage.status, "failed");
        assert_eq!(
            stored_usage.body_state(UsageBodyField::RequestBody),
            Some(UsageBodyCaptureState::Disabled)
        );
        assert!(!stored_usage
            .request_body
            .as_ref()
            .is_some_and(|body| body.is_present()));
        assert!(!stored_usage
            .provider_request_body
            .as_ref()
            .is_some_and(|body| body.is_present()));
        assert_eq!(
            stored_usage
                .request_metadata
                .as_ref()
                .and_then(|value| value.get("trace_id"))
                .and_then(|value| value.as_str()),
            Some("trace-claude-cli-usage-local-miss-large-123")
        );

        let stored_candidates = request_candidate_repository
            .list_by_request_id("trace-claude-cli-usage-local-miss-large-123")
            .await
            .expect("request candidate trace should read");
        assert_eq!(stored_candidates.len(), 1);
        assert_eq!(stored_candidates[0].status, RequestCandidateStatus::Skipped);
        assert_eq!(
            stored_candidates[0].skip_reason.as_deref(),
            Some("format_conversion_disabled")
        );
    }.await;
}
