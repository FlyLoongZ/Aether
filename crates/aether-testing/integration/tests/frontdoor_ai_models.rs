//! Public model-catalog and local image guard scenarios migrated out of the
//! gateway crate's `tests/frontdoor/ai.rs`.
//!
//! These drive the real gateway router with in-memory data states. Every
//! execution path is scripted through the public testkit closures; the only
//! upstream servers started here are fallback probes whose hit counter must
//! stay at zero.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use aether_contracts::headers::EXECUTION_PATH_HEADER;
use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::auth::{
    AuthApiKeyWriteRepository, ResolvedAuthApiKeySnapshot,
};
use aether_data_contracts::repository::candidate_selection::MinimalCandidateSelectionReadRepository;
use aether_data_contracts::repository::global_models::{
    StoredAdminGlobalModel, UpdateAdminGlobalModelRecord,
};
use aether_data_contracts::repository::provider_catalog::ProviderCatalogReadRepository;
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::global_models::InMemoryGlobalModelReadRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_gateway::testkit::{
    filter_eligible_model_rows, openai_image_gateway_max_generation_count,
    EXECUTION_PATH_LOCAL_AI_PUBLIC, EXECUTION_PATH_LOCAL_EXECUTION_RUNTIME_MISS,
};
use aether_gateway::{build_router_with_state, AppState};
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::any;
use axum::{Json, Router};
use serde_json::json;

use aether_integration_tests::support::frontdoor_ai_support::{
    codex_catalog_endpoint, codex_catalog_execution_result, codex_catalog_key,
    codex_catalog_provider, codex_models_snapshot, complete_codex_model_card, hash_api_key,
    sample_codex_models_candidate_row, sample_models_candidate_row, unrestricted_models_snapshot,
    wait_until, CachedToggleMinimalCandidateSelectionReadRepository,
    PendingMinimalCandidateSelectionReadRepository,
};

/// Fallback probe: a wildcard upstream that must never receive a request from
/// the locally-served routes under test.
fn fallback_probe(
    hits: Arc<Mutex<usize>>,
    response: impl Fn() -> axum::response::Response + Send + Sync + Clone + 'static,
) -> Router {
    Router::new().route(
        "/{*path}",
        any(move |_request: Request| {
            let hits = Arc::clone(&hits);
            let response = response.clone();
            async move {
                *hits.lock().expect("mutex should lock") += 1;
                response()
            }
        }),
    )
}

fn proxied_probe_response() -> axum::response::Response {
    Json(json!({"proxied": true})).into_response()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_public_openai_models_without_hitting_fallback_probe() {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), || {
        (StatusCode::OK, Body::from("proxied")).into_response()
    });
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-openai-models")),
        unrestricted_models_snapshot("key-1", "user-1"),
    )]));
    let candidate_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_models_candidate_row("provider-openai", "openai", "openai:chat", "gpt-5", 10),
            sample_models_candidate_row("provider-openai", "openai", "openai:chat", "gpt-4.1", 10),
        ]));

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(
                GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                    candidate_repository,
                    auth_repository,
                ),
            ),
    ))
    .await
    .expect("gateway should start");

    let response = reqwest::Client::new()
        .get(format!("{}/v1/models", gateway.base_url()))
        .header("authorization", "Bearer sk-openai-models")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["object"], "list");
    assert_eq!(payload["data"][0]["id"], "gpt-4.1");
    assert_eq!(payload["data"][1]["id"], "gpt-5");
    assert_eq!(payload["data"][0]["owned_by"], "aether");
    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_versioned_models_fail_closed_when_cached_auth_becomes_unusable_or_missing() {
    let mut auth_race_snapshot = codex_models_snapshot(
        "key-codex-models-auth-race",
        "user-codex-models-auth-race",
        &["future-alias"],
    );
    // This scenario exercises API-key cache invalidation, not provider
    // allowlist resolution. Keep the catalog dependency absent so the warm
    // request remains on the local models route while the key is usable.
    auth_race_snapshot.user_allowed_providers = None;
    auth_race_snapshot.api_key_allowed_providers = None;
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-codex-models-auth-race")),
        auth_race_snapshot,
    )]));
    let candidate_repository = Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(
        Vec::new(),
    ));
    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(
                GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                    candidate_repository,
                    auth_repository.clone(),
                ),
            ),
    ))
    .await
    .expect("gateway should start");
    let client = reqwest::Client::new();
    let models_url = format!("{}/v1/models?client_version=0.145.2", gateway.base_url());

    let warm_response = client
        .get(&models_url)
        .header("authorization", "Bearer sk-codex-models-auth-race")
        .send()
        .await
        .expect("initial versioned models request should succeed");
    assert_eq!(warm_response.status(), StatusCode::OK);

    assert!(auth_repository
        .set_user_api_key_locked(
            "user-codex-models-auth-race",
            "key-codex-models-auth-race",
            true,
        )
        .await
        .expect("locking the API key should succeed"));
    let locked_response = client
        .get(&models_url)
        .header("authorization", "Bearer sk-codex-models-auth-race")
        .send()
        .await
        .expect("locked versioned models request should complete");
    assert_eq!(locked_response.status(), StatusCode::UNAUTHORIZED);

    assert!(auth_repository
        .delete_user_api_key("user-codex-models-auth-race", "key-codex-models-auth-race")
        .await
        .expect("deleting the API key should succeed"));
    let missing_response = client
        .get(&models_url)
        .header("authorization", "Bearer sk-codex-models-auth-race")
        .send()
        .await
        .expect("missing versioned models request should complete");
    assert_eq!(missing_response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_serves_codex_model_cards_for_versioned_models_requests() {
    const PROVIDER_ID: &str = "provider-codex-models";
    const CATALOG_KEY_ID: &str = "key-provider-codex-models";
    const CATALOG_ENDPOINT_ID: &str = "endpoint-provider-codex-models";
    const SOURCE_MODELS: &[&str] = &[
        "gpt-future-dynamic",
        "gpt-future-legacy",
        "gpt-future-second",
        "gpt-hidden-direct",
    ];
    const GLOBAL_MODELS: &[&str] = &["future-alias", "legacy-alias"];

    let mut codex_rows = vec![
        sample_codex_models_candidate_row(PROVIDER_ID, "future-alias", "gpt-future-dynamic"),
        sample_codex_models_candidate_row(PROVIDER_ID, "legacy-alias", "gpt-future-legacy"),
        sample_codex_models_candidate_row(PROVIDER_ID, "second-alias", "gpt-future-second"),
        sample_codex_models_candidate_row(PROVIDER_ID, "hidden-alias", "gpt-hidden-direct"),
    ];
    for row in &mut codex_rows {
        row.key_allowed_models = Some(
            SOURCE_MODELS
                .iter()
                .map(|value| value.to_string())
                .collect(),
        );
    }
    let mut all_candidate_rows = codex_rows.clone();
    all_candidate_rows.push(sample_models_candidate_row(
        "provider-openai-responses",
        "openai",
        "openai:responses",
        "custom-responses-model",
        20,
    ));
    let candidate_repository = Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(
        all_candidate_rows,
    ));
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![
        (
            Some(hash_api_key("sk-codex-models")),
            codex_models_snapshot("key-codex-models", "user-codex-models", GLOBAL_MODELS),
        ),
        (
            Some(hash_api_key("sk-standard-models")),
            unrestricted_models_snapshot("key-standard-models", "user-standard-models"),
        ),
        (
            Some(hash_api_key("sk-codex-legacy-only")),
            codex_models_snapshot(
                "key-codex-legacy-only",
                "user-codex-legacy-only",
                &["legacy-alias"],
            ),
        ),
        (
            Some(hash_api_key("sk-codex-hidden-mixed")),
            codex_models_snapshot(
                "key-codex-hidden-mixed",
                "user-codex-hidden-mixed",
                &["future-alias", "hidden-alias"],
            ),
        ),
        (
            Some(hash_api_key("sk-codex-hidden-only")),
            codex_models_snapshot(
                "key-codex-hidden-only",
                "user-codex-hidden-only",
                &["hidden-alias"],
            ),
        ),
        (
            Some(hash_api_key("sk-codex-second-mixed")),
            codex_models_snapshot(
                "key-codex-second-mixed",
                "user-codex-second-mixed",
                &["future-alias", "second-alias"],
            ),
        ),
    ]));
    let original_catalog_key = codex_catalog_key(PROVIDER_ID, CATALOG_KEY_ID, SOURCE_MODELS);
    assert!(!original_catalog_key.auto_fetch_models);
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![codex_catalog_provider(PROVIDER_ID)],
        vec![codex_catalog_endpoint(PROVIDER_ID, CATALOG_ENDPOINT_ID)],
        vec![original_catalog_key.clone()],
    ));
    let data_state = GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
        candidate_repository.clone(),
        auth_repository,
    )
    .attach_provider_catalog_repository_for_tests(provider_catalog_repository.clone())
    .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY);
    let rows_before = candidate_repository
        .list_for_exact_api_format("openai:responses")
        .await
        .expect("candidate rows should load before request");
    let configured_rows = data_state
        .list_minimal_candidate_selection_rows_for_api_format("openai:responses")
        .await
        .expect("configured Codex candidate rows should be readable");
    let actual_auth = data_state
        .read_auth_api_key_snapshot(
            "user-codex-models",
            "key-codex-models",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        )
        .await
        .expect("Codex auth snapshot read should succeed")
        .expect("Codex auth snapshot should exist");

    let catalog_generation = Arc::new(AtomicUsize::new(0));
    let catalog_hits = Arc::new(AtomicUsize::new(0));
    let captured_plans = Arc::new(Mutex::new(Vec::<(String, Option<String>)>::new()));
    let generation_for_runtime = Arc::clone(&catalog_generation);
    let hits_for_runtime = Arc::clone(&catalog_hits);
    let plans_for_runtime = Arc::clone(&captured_plans);
    let state = AppState::new()
        .expect("gateway should build")
        .with_compressed_codex_catalog_timings_for_testkit()
        .with_execution_runtime_sync_override_for_testkit(move |plan| {
            plans_for_runtime
                .lock()
                .expect("plans mutex")
                .push((plan.url.clone(), plan.headers.get("user-agent").cloned()));
            if plan.url.contains("/models?") {
                hits_for_runtime.fetch_add(1, Ordering::SeqCst);
                let generation = generation_for_runtime.load(Ordering::SeqCst);
                if generation == 1 {
                    return Ok(codex_catalog_execution_result(
                        plan,
                        503,
                        json!({"error":{"message":"temporary catalog outage"}}),
                        None,
                    ));
                }

                let mut current = complete_codex_model_card("gpt-future-dynamic");
                let current_object = current.as_object_mut().expect("current card object");
                current_object.remove("base_instructions");
                current_object.insert(
                    "model_messages".to_string(),
                    json!({"instructions_template":"Use future dynamic instructions."}),
                );
                current_object.insert(
                    "future_capability".to_string(),
                    json!({"mode":"opaque-current"}),
                );

                let mut legacy = complete_codex_model_card("gpt-future-legacy");
                legacy["base_instructions"] = json!("Use legacy future instructions.");
                legacy["future_capability"] = json!({"mode":"opaque-legacy"});

                let mut models = vec![current, legacy];
                if generation >= 2 {
                    let mut second = complete_codex_model_card("gpt-future-second");
                    second
                        .as_object_mut()
                        .expect("second card object")
                        .remove("base_instructions");
                    second["model_messages"] =
                        json!({"instructions_template":"Use second future instructions."});
                    second["future_capability"] = json!({"mode":"added-without-code-change"});
                    models.push(second);
                    models.push(complete_codex_model_card("gpt-future-unmapped"));
                }
                let etag = if generation >= 2 {
                    "\"catalog-etag-v2\""
                } else {
                    "\"catalog-etag-v1\""
                };
                return Ok(codex_catalog_execution_result(
                    plan,
                    200,
                    json!({"models": models, "future_top_level": true}),
                    Some(etag),
                ));
            }

            Ok(codex_catalog_execution_result(
                plan,
                200,
                json!({
                    "id": "resp-future-dynamic",
                    "object": "response",
                    "model": "gpt-future-dynamic",
                    "output": [],
                    "usage": {
                        "input_tokens": 1,
                        "output_tokens": 2,
                        "total_tokens": 3
                    }
                }),
                Some("\"catalog-etag-v2\""),
            ))
        })
        .with_data_state_for_testkit(data_state);

    assert_eq!(
        configured_rows
            .iter()
            .filter(|row| row.provider_type == "codex")
            .count(),
        codex_rows.len()
    );
    let resolved_auth = ResolvedAuthApiKeySnapshot::from_stored(
        codex_models_snapshot("key-codex-models", "user-codex-models", GLOBAL_MODELS),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    );
    let eligible_rows = filter_eligible_model_rows(
        configured_rows.clone(),
        Some(&resolved_auth),
        "openai:responses",
    );
    assert_eq!(
        eligible_rows
            .iter()
            .filter(|row| row.provider_type == "codex")
            .count(),
        GLOBAL_MODELS.len(),
        "Codex fixture rows must survive the same provider/model/key authorization filters as the route"
    );
    assert_eq!(
        filter_eligible_model_rows(
            configured_rows.clone(),
            Some(&actual_auth),
            "openai:responses",
        )
        .iter()
        .filter(|row| row.provider_type == "codex")
        .count(),
        GLOBAL_MODELS.len(),
        "stored Codex auth snapshot must preserve every authorized manual mapping"
    );
    assert!(
        state
            .has_codex_catalog_transport_snapshot_for_testkit(
                PROVIDER_ID,
                CATALOG_ENDPOINT_ID,
                CATALOG_KEY_ID,
            )
            .await
            .expect("Codex catalog transport lookup should succeed"),
        "Codex catalog transport must be available even when auto_fetch_models is disabled"
    );

    let gateway = SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start");
    let client = reqwest::Client::new();

    let codex_response = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2-beta.7%2Bdesktop.9",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-models")
        .send()
        .await
        .expect("Codex models request should succeed");
    assert_eq!(codex_response.status(), StatusCode::OK);
    let codex_etag = codex_response
        .headers()
        .get(http::header::ETAG)
        .and_then(|value| value.to_str().ok())
        .map(ToOwned::to_owned);
    let codex_payload: serde_json::Value = codex_response
        .json()
        .await
        .expect("Codex models body should parse");
    assert_eq!(
        catalog_hits.load(Ordering::SeqCst),
        1,
        "cold Codex request must reach the upstream catalog once; payload={codex_payload}"
    );
    assert_eq!(codex_etag.as_deref(), Some("\"catalog-etag-v1\""));
    assert_eq!(codex_payload["models"].as_array().map(Vec::len), Some(2));
    let current_card = codex_payload["models"]
        .as_array()
        .and_then(|models| models.iter().find(|model| model["slug"] == "future-alias"))
        .expect("current model card should be projected");
    assert_eq!(
        current_card["model_messages"]["instructions_template"],
        "Use future dynamic instructions."
    );
    assert_eq!(
        current_card["future_capability"],
        json!({"mode":"opaque-current"})
    );
    assert_eq!(current_card["available_in_plans"], json!(["plus", "pro"]));
    assert!(current_card.get("base_instructions").is_none());
    assert!(current_card.get("id").is_none());
    assert!(current_card.get("api_formats").is_none());
    let legacy_card = codex_payload["models"]
        .as_array()
        .and_then(|models| models.iter().find(|model| model["slug"] == "legacy-alias"))
        .expect("legacy model card should be projected");
    assert_eq!(
        legacy_card["base_instructions"],
        "Use legacy future instructions."
    );
    assert_eq!(
        legacy_card["future_capability"],
        json!({"mode":"opaque-legacy"})
    );
    assert!(codex_payload["models"]
        .as_array()
        .is_some_and(
            |models| models.iter().all(|model| model["slug"] != "hidden-alias"
                && model["slug"] != "second-alias"
                && model["slug"] != "gpt-future-unmapped")
        ));
    assert!(codex_payload.get("object").is_none());
    assert_eq!(catalog_hits.load(Ordering::SeqCst), 1);

    let restricted_response = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-legacy-only")
        .send()
        .await
        .expect("restricted Codex models request should succeed");
    assert_eq!(restricted_response.status(), StatusCode::OK);
    let restricted_payload: serde_json::Value = restricted_response
        .json()
        .await
        .expect("restricted Codex models body should parse");
    assert_eq!(
        restricted_payload["models"].as_array().map(|models| models
            .iter()
            .map(|model| model["slug"].as_str().unwrap_or_default())
            .collect::<Vec<_>>()),
        Some(vec!["legacy-alias"])
    );
    assert_eq!(catalog_hits.load(Ordering::SeqCst), 1);

    let incomplete_authorized_response = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-hidden-mixed")
        .send()
        .await
        .expect("incomplete authorized Codex catalog request should succeed");
    assert_eq!(incomplete_authorized_response.status(), StatusCode::OK);
    assert_eq!(
        incomplete_authorized_response
            .headers()
            .get(http::header::ETAG)
            .and_then(|value| value.to_str().ok()),
        Some("\"catalog-etag-v1\"")
    );
    let incomplete_authorized_payload: serde_json::Value = incomplete_authorized_response
        .json()
        .await
        .expect("incomplete authorized Codex body should parse");
    assert_eq!(
        incomplete_authorized_payload["models"]
            .as_array()
            .map(|models| models
                .iter()
                .map(|model| model["slug"].as_str().unwrap_or_default())
                .collect::<Vec<_>>()),
        Some(vec!["future-alias"]),
        "one hidden or not-yet-described mapping must not erase valid dynamic cards"
    );
    assert_eq!(catalog_hits.load(Ordering::SeqCst), 1);

    let hidden_only_response = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-hidden-only")
        .send()
        .await
        .expect("hidden-only authorized Codex catalog request should succeed");
    assert_eq!(hidden_only_response.status(), StatusCode::OK);
    assert!(hidden_only_response
        .headers()
        .get(http::header::ETAG)
        .is_none());
    let hidden_only_payload: serde_json::Value = hidden_only_response
        .json()
        .await
        .expect("hidden-only authorized Codex body should parse");
    assert_eq!(
        hidden_only_payload["models"].as_array().map(Vec::len),
        Some(0),
        "a model absent from the authoritative upstream catalog must not receive a fabricated card"
    );
    assert_eq!(catalog_hits.load(Ordering::SeqCst), 1);

    let pending_second_response = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-second-mixed")
        .send()
        .await
        .expect("not-yet-published authorized model request should succeed");
    assert_eq!(pending_second_response.status(), StatusCode::OK);
    let pending_second_payload: serde_json::Value = pending_second_response
        .json()
        .await
        .expect("not-yet-published authorized model body should parse");
    assert_eq!(
        pending_second_payload["models"]
            .as_array()
            .map(|models| models
                .iter()
                .map(|model| model["slug"].as_str().unwrap_or_default())
                .collect::<Vec<_>>()),
        Some(vec!["future-alias"])
    );
    assert_eq!(catalog_hits.load(Ordering::SeqCst), 1);

    let captured_catalog_plan = captured_plans
        .lock()
        .expect("plans mutex")
        .iter()
        .find(|(url, _)| url.contains("/models?"))
        .cloned()
        .expect("catalog execution plan should be captured");
    assert_eq!(
        captured_catalog_plan.0,
        "https://chatgpt.example/backend-api/codex/models?client_version=0.145.2"
    );
    let captured_ua = captured_catalog_plan.1.expect("目录请求应包含 UA");
    assert!(captured_ua.starts_with("codex_cli_rs/0.145.2 ("));
    assert!(captured_ua.ends_with(") unknown"));

    let fresh_response = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-models")
        .send()
        .await
        .expect("fresh Codex models request should succeed");
    assert_eq!(fresh_response.status(), StatusCode::OK);
    assert_eq!(catalog_hits.load(Ordering::SeqCst), 1);

    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    catalog_generation.store(1, Ordering::SeqCst);
    let stale_started = std::time::Instant::now();
    let stale_response = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-models")
        .send()
        .await
        .expect("stale Codex models request should succeed");
    assert_eq!(stale_response.status(), StatusCode::OK);
    assert!(stale_started.elapsed() < std::time::Duration::from_millis(400));
    let stale_payload: serde_json::Value = stale_response
        .json()
        .await
        .expect("stale body should parse");
    assert!(stale_payload["models"]
        .as_array()
        .is_some_and(|models| models.iter().any(|model| model["slug"] == "future-alias")));
    wait_until(1_000, || catalog_hits.load(Ordering::SeqCst) >= 2).await;

    let failed_refresh_lkg_response = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-models")
        .send()
        .await
        .expect("failed refresh should keep serving LKG");
    let failed_refresh_lkg_payload: serde_json::Value = failed_refresh_lkg_response
        .json()
        .await
        .expect("failed refresh LKG body should parse");
    assert!(failed_refresh_lkg_payload["models"]
        .as_array()
        .is_some_and(|models| models.iter().any(|model| model["slug"] == "future-alias")));
    assert_eq!(catalog_hits.load(Ordering::SeqCst), 2);

    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    catalog_generation.store(2, Ordering::SeqCst);
    let refresh_trigger = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-models")
        .send()
        .await
        .expect("recovered refresh trigger should succeed");
    assert_eq!(refresh_trigger.status(), StatusCode::OK);
    wait_until(1_000, || catalog_hits.load(Ordering::SeqCst) >= 3).await;

    let updated_response = client
        .get(format!(
            "{}/v1/models?client_version=0.145.2",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-codex-second-mixed")
        .send()
        .await
        .expect("updated catalog request should succeed");
    assert_eq!(
        updated_response
            .headers()
            .get(http::header::ETAG)
            .and_then(|value| value.to_str().ok()),
        Some("\"catalog-etag-v2\"")
    );
    let updated_payload: serde_json::Value = updated_response
        .json()
        .await
        .expect("updated body should parse");
    assert!(updated_payload["models"]
        .as_array()
        .is_some_and(|models| models.iter().any(|model| {
            model["slug"] == "second-alias"
                && model["future_capability"] == json!({"mode":"added-without-code-change"})
        })));
    assert!(updated_payload["models"]
        .as_array()
        .is_some_and(|models| models.iter().all(|model| {
            model["slug"] != "hidden-alias" && model["slug"] != "gpt-future-unmapped"
        })));

    let stored_keys = provider_catalog_repository
        .list_keys_by_ids(&[CATALOG_KEY_ID.to_string()])
        .await
        .expect("catalog key should remain readable");
    assert_eq!(stored_keys.as_slice(), &[original_catalog_key]);
    let rows_after = candidate_repository
        .list_for_exact_api_format("openai:responses")
        .await
        .expect("candidate rows should load after request");
    assert_eq!(rows_after, rows_before);

    let inference_response = client
        .post(format!("{}/v1/responses", gateway.base_url()))
        .header(http::header::CONTENT_TYPE, "application/json")
        .header("authorization", "Bearer sk-codex-models")
        .body(r#"{"model":"future-alias","input":"hello","store":false}"#)
        .send()
        .await
        .expect("manual alias inference should succeed");
    assert_eq!(inference_response.status(), StatusCode::OK);
    let inference_payload: serde_json::Value = inference_response
        .json()
        .await
        .expect("inference body should parse");
    assert_eq!(inference_payload["model"], "gpt-future-dynamic");

    let standard_response = client
        .get(format!("{}/v1/models", gateway.base_url()))
        .header("authorization", "Bearer sk-standard-models")
        .send()
        .await
        .expect("standard models request should succeed");
    assert_eq!(standard_response.status(), StatusCode::OK);
    let standard_payload: serde_json::Value = standard_response
        .json()
        .await
        .expect("standard models body should parse");
    assert_eq!(standard_payload["object"], "list");
    assert!(standard_payload["data"].is_array());
    assert!(standard_payload.get("models").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_openai_models_list_drops_disabled_global_model_after_cache_invalidation() {
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-openai-models-cache")),
        unrestricted_models_snapshot("key-models-cache", "user-models-cache"),
    )]));
    let row = sample_models_candidate_row(
        "provider-openai-cache",
        "openai",
        "openai:chat",
        "gpt-5",
        10,
    );
    let global_model_id = row.global_model_id.clone();
    let candidate_repository = Arc::new(CachedToggleMinimalCandidateSelectionReadRepository::new(
        row.clone(),
    ));
    let global_model_repository = Arc::new(
        InMemoryGlobalModelReadRepository::seed(Vec::new()).with_admin_global_models(vec![
            StoredAdminGlobalModel::new(
                global_model_id.clone(),
                row.global_model_name.clone(),
                "GPT 5".to_string(),
                true,
                None,
                None,
                None,
                None,
                0,
                1,
                0,
                Some(aether_gateway_fixtures::ts(1_711_000_000)),
                Some(aether_gateway_fixtures::ts(1_711_000_000)),
            )
            .expect("global model should build"),
        ]),
    );
    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(
            GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                candidate_repository.clone(),
                auth_repository,
            )
            .with_global_model_repository_for_tests(global_model_repository),
        );
    let gateway = SpawnedServer::start(build_router_with_state(state.clone()))
        .await
        .expect("gateway should start");
    let client = reqwest::Client::new();

    let response = client
        .get(format!("{}/v1/models", gateway.base_url()))
        .header("authorization", "Bearer sk-openai-models-cache")
        .send()
        .await
        .expect("initial models request should succeed");
    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["data"][0]["id"], "gpt-5");

    candidate_repository.set_active(false);
    let disabled_global_model = UpdateAdminGlobalModelRecord::new(
        global_model_id,
        "GPT 5".to_string(),
        false,
        None,
        None,
        None,
        None,
    )
    .expect("global model update record should build");
    assert!(
        state
            .update_admin_global_model_for_testkit(&disabled_global_model)
            .await
            .expect("global model update should succeed"),
        "global model should update"
    );

    let response = client
        .get(format!("{}/v1/models", gateway.base_url()))
        .header("authorization", "Bearer sk-openai-models-cache")
        .send()
        .await
        .expect("models request after disable should succeed");
    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(
        payload["data"]
            .as_array()
            .expect("data should be an array")
            .len(),
        0
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_returns_empty_openai_models_when_candidate_rows_stall() {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), || {
        (StatusCode::OK, Body::from("proxied")).into_response()
    });
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-openai-models-stalled")),
        unrestricted_models_snapshot("key-stalled", "user-stalled"),
    )]));
    let candidate_repository = Arc::new(PendingMinimalCandidateSelectionReadRepository);

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_compressed_models_route_timings_for_testkit()
            .with_data_state_for_testkit(
                GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                    candidate_repository,
                    auth_repository,
                ),
            ),
    ))
    .await
    .expect("gateway should start");

    let response = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .expect("client should build")
        .get(format!("{}/v1/models", gateway.base_url()))
        .header("authorization", "Bearer sk-openai-models-stalled")
        .send()
        .await
        .expect("request should return before client timeout");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["object"], "list");
    assert_eq!(
        payload["data"]
            .as_array()
            .expect("data should be an array")
            .len(),
        0
    );
    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_returns_not_found_for_openai_model_detail_when_candidate_rows_stall() {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), || {
        (StatusCode::OK, Body::from("proxied")).into_response()
    });
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-openai-model-detail-stalled")),
        unrestricted_models_snapshot("key-detail-stalled", "user-detail-stalled"),
    )]));
    let candidate_repository = Arc::new(PendingMinimalCandidateSelectionReadRepository);

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_compressed_models_route_timings_for_testkit()
            .with_data_state_for_testkit(
                GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                    candidate_repository,
                    auth_repository,
                ),
            ),
    ))
    .await
    .expect("gateway should start");

    let response = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .build()
        .expect("client should build")
        .get(format!("{}/v1/models/gpt-stalled", gateway.base_url()))
        .header("authorization", "Bearer sk-openai-model-detail-stalled")
        .send()
        .await
        .expect("request should return before client timeout");

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["error"]["code"], "model_not_found");
    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_public_openai_models_with_cross_format_candidates_without_hitting_fallback_probe(
) {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), || {
        (StatusCode::OK, Body::from("proxied")).into_response()
    });
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-openai-models-cross-format")),
        unrestricted_models_snapshot("key-1", "user-1"),
    )]));
    let candidate_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_models_candidate_row(
                "provider-claude",
                "claude",
                "claude:messages",
                "claude-3-7-sonnet",
                10,
            ),
        ]));

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(
                GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                    candidate_repository,
                    auth_repository,
                ),
            ),
    ))
    .await
    .expect("gateway should start");

    let client = reqwest::Client::new();
    let list_response = client
        .get(format!("{}/v1/models", gateway.base_url()))
        .header("authorization", "Bearer sk-openai-models-cross-format")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(list_response.status(), StatusCode::OK);
    let list_payload: serde_json::Value =
        list_response.json().await.expect("json body should parse");
    assert_eq!(list_payload["object"], "list");
    assert_eq!(list_payload["data"][0]["id"], "claude-3-7-sonnet");
    assert_eq!(list_payload["data"][0]["owned_by"], "aether");

    let detail_response = client
        .get(format!(
            "{}/v1/models/claude-3-7-sonnet",
            gateway.base_url()
        ))
        .header("authorization", "Bearer sk-openai-models-cross-format")
        .send()
        .await
        .expect("request should succeed");
    assert_eq!(detail_response.status(), StatusCode::OK);
    let detail_payload: serde_json::Value = detail_response
        .json()
        .await
        .expect("json body should parse");
    assert_eq!(detail_payload["id"], "claude-3-7-sonnet");
    assert_eq!(detail_payload["owned_by"], "aether");

    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_public_claude_models_without_hitting_fallback_probe() {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), || {
        (StatusCode::OK, Body::from("proxied")).into_response()
    });
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-claude-models")),
        unrestricted_models_snapshot("key-claude", "user-claude"),
    )]));
    let candidate_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_models_candidate_row(
                "provider-claude",
                "claude",
                "claude:messages",
                "claude-3-7-sonnet",
                10,
            ),
            sample_models_candidate_row(
                "provider-claude",
                "claude",
                "claude:messages",
                "claude-3-5-haiku",
                10,
            ),
        ]));

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(
                GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                    candidate_repository,
                    auth_repository,
                ),
            ),
    ))
    .await
    .expect("gateway should start");

    let response = reqwest::Client::new()
        .get(format!("{}/v1/models?limit=1", gateway.base_url()))
        .header("x-api-key", "sk-claude-models")
        .header("anthropic-version", "2023-06-01")
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["data"][0]["id"], "claude-3-5-haiku");
    assert_eq!(payload["first_id"], "claude-3-5-haiku");
    assert_eq!(payload["last_id"], "claude-3-5-haiku");
    assert_eq!(payload["has_more"], true);
    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_public_gemini_models_without_hitting_fallback_probe() {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), || {
        (StatusCode::OK, Body::from("proxied")).into_response()
    });
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-gemini-models")),
        unrestricted_models_snapshot("key-gemini", "user-gemini"),
    )]));
    let candidate_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            sample_models_candidate_row(
                "provider-gemini",
                "gemini",
                "gemini:generate_content",
                "gemini-2.5-flash",
                10,
            ),
            sample_models_candidate_row(
                "provider-gemini",
                "gemini",
                "gemini:generate_content",
                "gemini-2.5-pro",
                10,
            ),
        ]));

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(
                GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                    candidate_repository,
                    auth_repository,
                ),
            ),
    ))
    .await
    .expect("gateway should start");

    let response = reqwest::Client::new()
        .get(format!(
            "{}/v1beta/models?pageSize=1&key=sk-gemini-models",
            gateway.base_url()
        ))
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::OK);
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(payload["models"][0]["name"], "models/gemini-2.5-flash");
    assert_eq!(payload["nextPageToken"], "1");
    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_handles_antigravity_v1internal_control_plane_without_proxying() {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), proxied_probe_response);
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new().expect("gateway should build"),
    ))
    .await
    .expect("gateway should start");
    let client = reqwest::Client::new();

    let user_settings = json!({
        "preferredModelId": "gemini-3.1-flash-lite",
        "theme": "dark"
    });
    let requests = vec![
        (
            "/v1internal:loadCodeAssist",
            json!({"metadata": {"ideType": "ANTIGRAVITY_CLI"}}),
        ),
        (
            "/v1internal:fetchAvailableModels",
            json!({"project": "aether-antigravity-local"}),
        ),
        (
            "/v1internal:retrieveUserQuotaSummary",
            json!({"project": "aether-antigravity-local"}),
        ),
        (
            "/v1internal:fetchUserInfo",
            json!({"project": "aether-antigravity-local"}),
        ),
        (
            "/v1internal:fetchAdminControls",
            json!({"project": "aether-antigravity-local"}),
        ),
        ("/v1internal:listExperiments", json!({})),
        (
            "/v1internal:recordCodeAssistMetrics",
            json!({
                "project": "aether-antigravity-local",
                "requestId": "opaque-request-id",
                "metrics": []
            }),
        ),
        (
            "/v1internal:writeTrajectoryAcls",
            json!({"trajectoryId": "trajectory-ant-123"}),
        ),
        (
            "/v1internal:setUserSettings",
            json!({"userSettings": user_settings.clone()}),
        ),
    ];

    for (path, request_body) in requests {
        let response = client
            .post(format!("{}{path}", gateway.base_url()))
            .header("authorization", "Bearer ant-access-token")
            .header("user-agent", "antigravity/cli/1.0.2 linux/arm64")
            .json(&request_body)
            .send()
            .await
            .expect("request should succeed");

        assert_eq!(response.status(), StatusCode::OK, "path {path}");
        let payload: serde_json::Value = response.json().await.expect("json body should parse");

        match path {
            "/v1internal:loadCodeAssist" => {
                assert_eq!(
                    payload["cloudaicompanionProject"],
                    "aether-antigravity-local"
                );
                assert_eq!(payload["currentTier"]["id"], "free-tier");
                assert_eq!(payload["currentTier"]["name"], "Antigravity");
                assert_eq!(payload["paidTier"]["id"], "g1-pro-tier");
                assert_eq!(payload["gcpManaged"], false);
                assert_eq!(payload["allowedTiers"][0]["id"], "free-tier");
                assert_eq!(payload["allowedTiers"][0]["isDefault"], true);
                assert_eq!(payload["allowedTiers"][1]["id"], "standard-tier");
                assert_eq!(
                    payload["upgradeSubscriptionUri"],
                    "https://codeassist.google.com/upgrade"
                );
            }
            "/v1internal:fetchAvailableModels" => {
                assert_eq!(payload["defaultAgentModelId"], "gemini-3.5-flash-low");
                assert_eq!(
                    payload["tieredModelIds"]["flash"],
                    json!(["gemini-3-flash-agent"])
                );
                assert_eq!(
                    payload["tieredModelIds"]["pro"],
                    json!(["gemini-3.1-pro-low"])
                );
                assert_eq!(
                    payload["models"]["gemini-3-flash-agent"]["displayName"],
                    "Gemini 3.5 Flash (High)"
                );
                assert_eq!(
                    payload["models"]["gemini-3.5-flash-low"]["displayName"],
                    "Gemini 3.5 Flash (Medium)"
                );
                assert_eq!(
                    payload["models"]["gemini-3.5-flash-extra-low"]["displayName"],
                    "Gemini 3.5 Flash (Low)"
                );
                assert_eq!(
                    payload["models"]["gemini-pro-agent"]["displayName"],
                    "Gemini 3.1 Pro (High)"
                );
                assert_eq!(
                    payload["models"]["claude-opus-4-6-thinking"]["displayName"],
                    "Claude Opus 4.6 (Thinking)"
                );
                assert_eq!(
                    payload["models"]["gpt-oss-120b-medium"]["displayName"],
                    "GPT-OSS 120B (Medium)"
                );
                assert_eq!(
                    payload["models"]["gemini-pro-agent"]["model"],
                    "MODEL_PLACEHOLDER_M16"
                );
                assert_eq!(
                    payload["models"]["gemini-3.1-pro-high"]["model"],
                    "MODEL_PLACEHOLDER_M37"
                );
                assert_eq!(
                    payload["models"]["gemini-3.5-flash-extra-low"]["model"],
                    "MODEL_PLACEHOLDER_M187"
                );
                assert_eq!(
                    payload["models"]["claude-sonnet-4-6"]["apiProvider"],
                    "API_PROVIDER_ANTHROPIC_VERTEX"
                );
                assert_eq!(
                    payload["models"]["gpt-oss-120b-medium"]["apiProvider"],
                    "API_PROVIDER_OPENAI_VERTEX"
                );
                assert_eq!(
                    payload["models"]["gemini-3.5-flash-low"]["apiProvider"],
                    "API_PROVIDER_GOOGLE_GEMINI"
                );
                assert_eq!(
                    payload["models"]["gemini-2.5-flash-lite"]["model"],
                    "MODEL_GOOGLE_GEMINI_2_5_FLASH_LITE"
                );
                assert_eq!(
                    payload["agentModelSorts"][0]["groups"][0]["modelIds"],
                    json!([
                        "gemini-3.5-flash-low",
                        "gemini-3-flash-agent",
                        "gemini-3.5-flash-extra-low",
                        "gemini-3.1-pro-low",
                        "gemini-pro-agent",
                        "claude-sonnet-4-6",
                        "claude-opus-4-6-thinking",
                        "gpt-oss-120b-medium"
                    ])
                );
                assert_eq!(
                    payload["deprecatedModelIds"]["gemini-3.1-pro-high"]["newModelId"],
                    "gemini-pro-agent"
                );
                assert_eq!(payload["commandModelIds"], json!(["gemini-3-flash"]));
                assert_eq!(
                    payload["imageGenerationModelIds"],
                    json!(["gemini-3.1-flash-image"])
                );
                assert_eq!(payload["tabModelIds"], json!(["chat_20706", "chat_23310"]));
                assert_eq!(payload["mqueryModelIds"], json!(["gemini-3.1-flash-lite"]));
                assert_eq!(
                    payload["webSearchModelIds"],
                    json!(["gemini-3.1-flash-lite"])
                );
                assert_eq!(
                    payload["commitMessageModelIds"],
                    json!(["gemini-3.1-flash-lite"])
                );
            }
            "/v1internal:fetchUserInfo" => {
                assert_eq!(payload["regionCode"], "US");
                assert_eq!(
                    payload["userSettings"]["preferredModelId"],
                    "gemini-3.5-flash-low"
                );
            }
            "/v1internal:retrieveUserQuotaSummary" => {
                assert_eq!(payload["description"], "");
                assert_eq!(payload["groups"], json!([]));
            }
            "/v1internal:fetchAdminControls" => {
                assert_eq!(payload, json!({}));
            }
            "/v1internal:listExperiments" => {
                assert_eq!(payload["experimentIds"], json!([]));
                assert_eq!(payload["flags"], json!([]));
            }
            "/v1internal:recordCodeAssistMetrics" => {
                assert_eq!(payload, json!({}));
            }
            "/v1internal:writeTrajectoryAcls" => {
                assert_eq!(payload, json!({}));
            }
            "/v1internal:setUserSettings" => {
                assert_eq!(payload["userSettings"], user_settings);
            }
            other => panic!("unexpected path {other}"),
        }
    }

    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_does_not_locally_reject_image_model_name_on_chat_completions() {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), proxied_probe_response);
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-openai-chat-image-model")),
        unrestricted_models_snapshot(
            "key-openai-chat-image-model",
            "user-openai-chat-image-model",
        ),
    )]));

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(
                GatewayDataState::with_auth_api_key_reader_for_tests(auth_repository)
                    .with_system_default_routing_group_for_tests(),
            ),
    ))
    .await
    .expect("gateway should start");

    let response = reqwest::Client::new()
        .post(format!("{}/v1/chat/completions", gateway.base_url()))
        .header("authorization", "Bearer sk-openai-chat-image-model")
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(
            serde_json::to_vec(&json!({
                "model": "gpt-image-2",
                "messages": [{"role": "user", "content": "hello"}]
            }))
            .expect("request body should encode"),
        )
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        response
            .headers()
            .get(EXECUTION_PATH_HEADER)
            .and_then(|value| value.to_str().ok()),
        Some(EXECUTION_PATH_LOCAL_EXECUTION_RUNTIME_MISS)
    );
    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_rejects_image_request_above_gateway_limit_without_hitting_fallback_probe() {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), proxied_probe_response);
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-openai-image-n")),
        unrestricted_models_snapshot("key-openai-image-n", "user-openai-image-n"),
    )]));

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(GatewayDataState::with_auth_api_key_reader_for_tests(
                auth_repository,
            )),
    ))
    .await
    .expect("gateway should start");

    let response = reqwest::Client::new()
        .post(format!("{}/v1/images/generations", gateway.base_url()))
        .header("authorization", "Bearer sk-openai-image-n")
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(
            serde_json::to_vec(&json!({
                "model": "grok-imagine-image-lite",
                "prompt": "draw",
                "n": openai_image_gateway_max_generation_count() + 1,
                "response_format": "b64_json"
            }))
            .expect("request body should encode"),
        )
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        response
            .headers()
            .get(EXECUTION_PATH_HEADER)
            .and_then(|value| value.to_str().ok()),
        Some(EXECUTION_PATH_LOCAL_AI_PUBLIC)
    );
    let payload: serde_json::Value = response.json().await.expect("json body should parse");
    assert_eq!(
        payload["detail"],
        format!(
            "当前图片反代仅支持 n=1..{}",
            openai_image_gateway_max_generation_count()
        )
    );
    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_does_not_mount_image_variation_route_without_hitting_fallback_probe() {
    let fallback_probe_hits = Arc::new(Mutex::new(0usize));
    let fallback_probe = fallback_probe(Arc::clone(&fallback_probe_hits), proxied_probe_response);
    let _fallback_probe = SpawnedServer::start(fallback_probe)
        .await
        .expect("fallback probe should start");

    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-openai-image-variation")),
        unrestricted_models_snapshot("key-openai-image-variation", "user-openai-image-variation"),
    )]));

    let gateway = SpawnedServer::start(build_router_with_state(
        AppState::new()
            .expect("gateway should build")
            .with_data_state_for_testkit(GatewayDataState::with_auth_api_key_reader_for_tests(
                auth_repository,
            )),
    ))
    .await
    .expect("gateway should start");

    let response = reqwest::Client::new()
        .post(format!("{}/v1/images/variations", gateway.base_url()))
        .header("authorization", "Bearer sk-openai-image-variation")
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(
            serde_json::to_vec(&json!({
                "model": "dall-e-2",
                "response_format": "url"
            }))
            .expect("request body should encode"),
        )
        .send()
        .await
        .expect("request should succeed");

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(*fallback_probe_hits.lock().expect("mutex should lock"), 0);
}
