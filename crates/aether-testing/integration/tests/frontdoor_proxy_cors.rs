//! Proxied-response CORS headers against the real gateway router.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_data_memory::usage::InMemoryUsageReadRepository;
use aether_gateway::{build_router_with_state, AppState, FrontdoorCorsConfig};
use aether_gateway_data::GatewayDataState;
use aether_gateway_fixtures::{
    local_openai_auth_snapshot, local_openai_candidate_row, local_openai_endpoint,
    local_openai_key, local_openai_provider, LocalOpenAiSpec,
};
use aether_testkit::SpawnedServer;
use serde_json::json;
use sha2::{Digest, Sha256};

const LOCAL_OPENAI_SPEC: LocalOpenAiSpec<'_> = LocalOpenAiSpec {
    id_suffix: "openai-usage-local-1",
    provider_name: "openai",
    provider_priority: 1,
    secret: "sk-upstream-openai",
};

fn hash_api_key(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

#[tokio::test]
async fn gateway_adds_cors_headers_to_proxied_responses() {
    let execution_runtime_hits = Arc::new(AtomicUsize::new(0));
    let hits = Arc::clone(&execution_runtime_hits);

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-client-openai-cors")),
        local_openai_auth_snapshot("api-key-openai-cors-1", "user-openai-cors-1"),
    )]));
    let candidate_selection_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            local_openai_candidate_row(&LOCAL_OPENAI_SPEC),
        ]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![local_openai_provider(&LOCAL_OPENAI_SPEC)],
        vec![local_openai_endpoint(
            &LOCAL_OPENAI_SPEC,
            "https://api.openai.example/v1",
        )],
        vec![local_openai_key(&LOCAL_OPENAI_SPEC)],
    ));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());

    let data_state = GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
        auth_repository,
        candidate_selection_repository,
        provider_catalog_repository,
        request_candidate_repository,
        usage_repository,
        DEVELOPMENT_ENCRYPTION_KEY,
    );
    let state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_testkit(move |_plan| {
            hits.fetch_add(1, Ordering::SeqCst);
            serde_json::from_value(json!({
                "request_id": "trace-openai-cors-proxy-123",
                "status_code": 200,
                "headers": {
                    "content-type": "application/json"
                },
                "body": {
                    "json_body": {
                        "id": "chatcmpl-cors-proxy-123",
                        "object": "chat.completion",
                        "model": "gpt-5-upstream",
                        "choices": []
                    }
                }
            }))
            .map_err(|error| error.to_string())
        })
        .with_frontdoor_cors_config(
            FrontdoorCorsConfig::new(vec!["http://localhost:3000".to_string()], true)
                .expect("cors config should build"),
        )
        .with_data_state_for_testkit(data_state);

    let gateway = SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start");
    let response = reqwest::Client::new()
        .post(format!("{}/v1/chat/completions", gateway.base_url()))
        .header("origin", "http://localhost:3000")
        .header(http::header::AUTHORIZATION, "Bearer sk-client-openai-cors")
        .header(http::header::CONTENT_TYPE, "application/json")
        .body("{\"model\":\"gpt-5\",\"messages\":[]}")
        .send()
        .await
        .expect("proxy request should succeed");

    let status = response.status();
    let response_headers = response.headers().clone();
    let body = response.text().await.expect("body should read");
    assert_eq!(
        status,
        reqwest::StatusCode::OK,
        "body={body} headers={response_headers:?}"
    );
    let body: serde_json::Value = serde_json::from_str(&body).expect("body should parse");
    assert_eq!(body["id"], "chatcmpl-cors-proxy-123");
    assert_eq!(
        response_headers
            .get("access-control-allow-origin")
            .expect("allow origin header"),
        "http://localhost:3000"
    );
    let expose_headers = response_headers
        .get("access-control-expose-headers")
        .expect("expose headers header")
        .to_str()
        .expect("expose headers should be ascii")
        .to_ascii_lowercase();
    assert!(!expose_headers.contains('*'));
    for name in [
        aether_contracts::headers::TRACE_ID_HEADER,
        "retry-after",
        "content-disposition",
        "x-aether-body-encoding",
        "x-aether-body-field",
        "x-aether-body-error",
        "x-aether-body-truncated",
        "x-aether-body-size",
        "x-aether-usage-id",
        "x-aether-build-version",
    ] {
        assert!(
            expose_headers
                .split(',')
                .any(|header| header.trim() == name),
            "{name} must be exposed"
        );
    }
    assert_eq!(execution_runtime_hits.load(Ordering::SeqCst), 1);
}
