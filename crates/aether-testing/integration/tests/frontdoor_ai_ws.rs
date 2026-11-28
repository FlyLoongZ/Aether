//! WebSocket relay scenarios migrated out of the gateway crate's
//! `tests/frontdoor/ai.rs`.
//!
//! Each scenario starts a protocol-aware mock upstream on a real loopback
//! socket, mounts the real gateway router, and drives the public WebSocket
//! surface the way a client would. The execution runtime for call-creation
//! scenarios is scripted through the public testkit closures; the relay
//! scenarios intentionally use an upstream socket because the transparent
//! relay is the behavior under test.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use aether_contracts::{ExecutionResult, ExecutionTelemetry, ResponseBody};
use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::usage::{UsageAuditListQuery, UsageReadRepository};
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_data_memory::usage::InMemoryUsageReadRepository;
use aether_gateway::{build_router_with_state, AppState, UsageRuntimeConfig};
use aether_gateway_data::GatewayDataState;
use aether_testkit::SpawnedServer;
use axum::routing::get;
use axum::Router;
use base64::Engine as _;
use serde_json::json;
use tokio::sync::oneshot;
use wreq::ws::message::Message as WreqWsMessage;

mod frontdoor_ai_support;

use aether_gateway_fixtures::{
    sample_endpoint, sample_key, sample_provider, seal_catalog_auth_config,
};
use frontdoor_ai_support::{
    codex_catalog_provider, codex_live_catalog_endpoint, codex_live_catalog_key,
    codex_live_snapshot, hash_api_key, mock_codex_live_sideband_websocket,
    mock_codex_live_websocket, mock_openai_realtime_websocket, receive_codex_live_json,
    receive_realtime_message, sample_codex_live_candidate_row, sample_models_candidate_row,
    CodexLiveDirectTestDialect, CodexLiveWebRtcTestDialect, ObservedCodexLiveSideband,
    ObservedCodexLiveWebSocket, ObservedOpenAiRealtimeWebSocket,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_relays_openai_realtime_audio_and_future_events_opaquely() {
    const PROVIDER_ID: &str = "provider-openai-realtime";
    const ENDPOINT_ID: &str = "endpoint-provider-openai-realtime";
    const UPSTREAM_KEY_ID: &str = "key-provider-openai-realtime";
    const CLIENT_MODEL: &str = "realtime-client-alias";
    const PROVIDER_MODEL: &str = "gpt-realtime-future";

    let (observed_tx, observed_rx) = oneshot::channel();
    let upstream_state = Arc::new(Mutex::new(Some(observed_tx)));
    let upstream = Router::new()
        .route("/v1/realtime", get(mock_openai_realtime_websocket))
        .with_state(upstream_state);
    let upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");

    let mut row =
        sample_models_candidate_row(PROVIDER_ID, "openai", "openai:realtime", CLIENT_MODEL, 10);
    row.endpoint_api_family = Some("openai".to_string());
    row.endpoint_kind = Some("realtime".to_string());
    row.key_allowed_models = Some(vec![PROVIDER_MODEL.to_string()]);
    row.model_provider_model_name = PROVIDER_MODEL.to_string();
    row.model_provider_model_mappings = Some(vec![
        aether_data_contracts::repository::candidate_selection::StoredProviderModelMapping {
            name: PROVIDER_MODEL.to_string(),
            priority: 1,
            api_formats: Some(vec!["openai:realtime".to_string()]),
            endpoint_ids: None,
            operations: None,
        },
    ]);
    let candidate_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            row,
        ]));

    let mut downstream_snapshot = frontdoor_ai_support::unrestricted_models_snapshot(
        "gateway-key-openai-realtime",
        "user-openai-realtime",
    );
    downstream_snapshot.user_allowed_providers = Some(vec!["openai".to_string()]);
    downstream_snapshot.api_key_allowed_providers = Some(vec!["openai".to_string()]);
    downstream_snapshot.user_allowed_api_formats = Some(vec!["openai:realtime".to_string()]);
    downstream_snapshot.api_key_allowed_api_formats = Some(vec!["openai:realtime".to_string()]);
    downstream_snapshot.user_allowed_models = Some(vec![CLIENT_MODEL.to_string()]);
    downstream_snapshot.api_key_allowed_models = Some(vec![CLIENT_MODEL.to_string()]);
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-openai-realtime")),
        downstream_snapshot,
    )]));

    let provider = sample_provider(PROVIDER_ID, "openai", 10);
    let mut endpoint = sample_endpoint(
        ENDPOINT_ID,
        PROVIDER_ID,
        "openai:realtime",
        format!("{}/v1", upstream.base_url()).as_str(),
    );
    endpoint.api_family = Some("openai".to_string());
    endpoint.endpoint_kind = Some("realtime".to_string());
    endpoint.header_rules = Some(json!([
        {"action": "set", "key": "x-upstream-realtime-route", "value": "opaque"}
    ]));
    let mut upstream_key = sample_key(
        UPSTREAM_KEY_ID,
        PROVIDER_ID,
        "openai:realtime",
        "realtime-upstream-secret",
    );
    upstream_key.allowed_models = Some(json!([PROVIDER_MODEL]));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        vec![endpoint],
        vec![upstream_key],
    ));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());

    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(
            GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                auth_repository,
                candidate_repository,
                provider_catalog_repository,
                request_candidate_repository,
                Arc::clone(&usage_repository),
                DEVELOPMENT_ENCRYPTION_KEY,
            ),
        )
        .with_usage_runtime_for_testkit(UsageRuntimeConfig {
            enabled: true,
            ..UsageRuntimeConfig::default()
        });
    let gateway = SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start");
    let gateway_ws_base = gateway.base_url().replacen("http://", "ws://", 1);

    let mut handshake_headers = http::HeaderMap::new();
    handshake_headers.insert(
        http::header::AUTHORIZATION,
        http::HeaderValue::from_static("Bearer sk-openai-realtime"),
    );
    let invalid_model_response = wreq::Client::new()
        .websocket(format!(
            "{gateway_ws_base}/v1/realtime?model={CLIENT_MODEL}&model=duplicate"
        ))
        .headers(handshake_headers.clone())
        .send()
        .await
        .expect("invalid Realtime model query should return an HTTP response");
    assert_eq!(
        invalid_model_response.status(),
        http::StatusCode::BAD_REQUEST
    );

    let rejected_upstream_response = wreq::Client::new()
        .websocket(format!(
            "{gateway_ws_base}/v1/realtime?upstream_reject=1&model={CLIENT_MODEL}"
        ))
        .headers(handshake_headers.clone())
        .send()
        .await
        .expect("rejected upstream Realtime handshake should stay an HTTP response");
    assert_eq!(
        rejected_upstream_response.status(),
        http::StatusCode::BAD_GATEWAY
    );

    let response = wreq::Client::new()
        .websocket(format!(
            "{gateway_ws_base}/v1/realtime?trace=opaque&model={CLIENT_MODEL}"
        ))
        .headers(handshake_headers)
        .send()
        .await
        .expect("Realtime gateway WebSocket handshake should complete");
    assert_eq!(response.status(), http::StatusCode::SWITCHING_PROTOCOLS);
    let mut socket = response
        .into_websocket()
        .await
        .expect("Realtime gateway response should upgrade");

    let session_update = json!({
        "type": "session.update",
        "session": {
            "modalities": ["audio", "text"],
            "future_session_capability": {"opaque": true, "revision": 23}
        },
        "future_event_field": [1, {"nested": true}]
    });
    let audio_append = json!({
        "type": "input_audio_buffer.append",
        "audio": "AQIDBA==",
        "future_audio_field": {"codec_revision": 7}
    });
    socket
        .send(WreqWsMessage::Text(session_update.to_string().into()))
        .await
        .expect("Realtime session.update should send");
    socket
        .send(WreqWsMessage::Text(audio_append.to_string().into()))
        .await
        .expect("Realtime audio append should send");
    socket
        .send(WreqWsMessage::Binary(vec![0, 1, 2, 255].into()))
        .await
        .expect("Realtime binary frame should send");

    let audio_delta = receive_realtime_message(&mut socket).await;
    let WreqWsMessage::Text(audio_delta) = audio_delta else {
        panic!("Realtime audio delta should remain a text frame");
    };
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(audio_delta.as_str())
            .expect("Realtime audio delta should remain valid JSON"),
        json!({
            "type": "response.audio.delta",
            "delta": "BQYHCA==",
            "future_server_field": {"opaque": true, "revision": 29}
        })
    );
    match receive_realtime_message(&mut socket).await {
        WreqWsMessage::Binary(data) => assert_eq!(data.as_ref(), &[9, 8, 7]),
        other => panic!("Realtime binary response changed frame type: {other:?}"),
    }
    let response_done = receive_realtime_message(&mut socket).await;
    let WreqWsMessage::Text(response_done) = response_done else {
        panic!("Realtime response.done should remain a text frame");
    };
    let response_done: serde_json::Value = serde_json::from_str(response_done.as_str())
        .expect("Realtime response.done should remain valid JSON");
    assert_eq!(response_done["type"], "response.done");
    assert_eq!(response_done["future_done_field"]["opaque"], true);
    assert_eq!(response_done["response"]["usage"]["input_tokens"], 12);
    assert_eq!(
        response_done["response"]["usage"]["output_token_details"]["audio_tokens"],
        3
    );
    match receive_realtime_message(&mut socket).await {
        WreqWsMessage::Close(_) => {}
        other => panic!("Realtime upstream close changed frame type: {other:?}"),
    }

    let observed: ObservedOpenAiRealtimeWebSocket =
        tokio::time::timeout(std::time::Duration::from_secs(2), observed_rx)
            .await
            .expect("mock Realtime upstream should report before timeout")
            .expect("mock Realtime observation channel should remain open");
    assert_eq!(
        observed.request_target,
        format!("/v1/realtime?trace=opaque&model={PROVIDER_MODEL}")
    );
    assert_eq!(
        observed.authorization.as_deref(),
        Some("Bearer realtime-upstream-secret")
    );
    assert_eq!(observed.route_header.as_deref(), Some("opaque"));
    assert_eq!(observed.session_update, session_update);
    assert_eq!(observed.audio_append, audio_append);
    assert_eq!(observed.binary_frame, vec![0, 1, 2, 255]);

    let realtime_usage = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let records = usage_repository
                .list_usage_audits(&UsageAuditListQuery::default())
                .await
                .expect("Realtime usage audit list should load");
            if let Some(record) = records
                .into_iter()
                .find(|record| record.request_type.as_deref() == Some("realtime"))
            {
                break record;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("Realtime session usage audit should be persisted before timeout");
    assert_eq!(realtime_usage.status, "completed");
    assert_eq!(
        realtime_usage.api_format.as_deref(),
        Some("openai:realtime")
    );
    assert_eq!(
        realtime_usage.endpoint_api_format.as_deref(),
        Some("openai:realtime")
    );
    assert!(realtime_usage.is_websocket());
    assert_eq!(
        realtime_usage.websocket_transport(),
        Some("openai_realtime")
    );
    assert!(realtime_usage.usage_available());
    assert!(!realtime_usage.usage_pricing_available());
    assert_eq!(realtime_usage.billing_status, "void");
    assert_eq!(realtime_usage.input_tokens, 12);
    assert_eq!(realtime_usage.output_tokens, 7);
    assert_eq!(realtime_usage.total_tokens, 19);
    assert_eq!(realtime_usage.cache_read_input_tokens, 4);
    assert_eq!(realtime_usage.total_cost_usd, 0.0);
    assert_eq!(realtime_usage.actual_total_cost_usd, 0.0);
    let realtime_metadata = realtime_usage
        .request_metadata
        .as_ref()
        .expect("Realtime usage metadata should be present");
    assert_eq!(
        realtime_metadata["realtime_session"]["usage_scope"],
        "response_done"
    );
    assert_eq!(
        realtime_metadata["realtime_session"]["input_audio_tokens"],
        5
    );
    assert_eq!(
        realtime_metadata["realtime_session"]["output_audio_tokens"],
        3
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_creates_bound_codex_live_oauth_calls_with_legacy_responses_mapping() {
    run_codex_live_oauth_frontdoor_scenario(CodexLiveWebRtcTestDialect::LegacyLive).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_creates_bound_codex_realtime_oauth_calls_with_legacy_responses_mapping() {
    run_codex_live_oauth_frontdoor_scenario(CodexLiveWebRtcTestDialect::Realtime).await;
}

async fn run_codex_live_oauth_frontdoor_scenario(dialect: CodexLiveWebRtcTestDialect) {
    const PROVIDER_ID: &str = "provider-codex-live";
    const ENDPOINT_ID: &str = "endpoint-provider-codex-live";
    const UPSTREAM_KEY_ID: &str = "key-provider-codex-live";
    const CLIENT_MODEL: &str = "live-future-alias";
    const PROVIDER_MODEL: &str = "gpt-future-live";
    const CALL_ID: &str = "rtc_frontdoor_live";

    let mut row = sample_codex_live_candidate_row(PROVIDER_ID, CLIENT_MODEL, PROVIDER_MODEL);
    // Existing Codex associations predate the dedicated Live format. The
    // provider-aware compatibility rule must carry their Responses-scoped
    // source mapping through the complete scheduler, not only the repository
    // fast path.
    if let Some(mappings) = row.model_provider_model_mappings.as_mut() {
        for mapping in mappings {
            mapping.api_formats = Some(vec!["openai:responses".to_string()]);
        }
    }
    row.key_allowed_models = Some(vec![PROVIDER_MODEL.to_string()]);
    let candidate_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            row,
        ]));
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-codex-live")),
        codex_live_snapshot("gateway-key-codex-live", "user-codex-live", &[CLIENT_MODEL]),
    )]));

    let mut provider = codex_catalog_provider(PROVIDER_ID);
    provider.config = Some(json!({
        "responses_websocket": {"enabled": true},
        "codex": {"fingerprint_convergence_enabled": true}
    }));
    let mut endpoint = codex_live_catalog_endpoint(PROVIDER_ID, ENDPOINT_ID);
    endpoint.base_url = "https://chatgpt.com/backend-api/codex".to_string();
    let mut upstream_key = codex_live_catalog_key(PROVIDER_ID, UPSTREAM_KEY_ID, &[PROVIDER_MODEL]);
    upstream_key.auth_type = "oauth".to_string();
    upstream_key.encrypted_auth_config = Some(seal_catalog_auth_config(
        PROVIDER_ID,
        UPSTREAM_KEY_ID,
        r#"{"account_id":"account-live-1","is_fedramp":true}"#,
    ));
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        vec![endpoint],
        vec![upstream_key],
    ));
    let request_candidate_repository = Arc::new(InMemoryRequestCandidateRepository::default());
    let usage_repository = Arc::new(InMemoryUsageReadRepository::default());

    let captured_plan = Arc::new(Mutex::new(None::<aether_contracts::ExecutionPlan>));
    let captured_plan_for_runtime = Arc::clone(&captured_plan);
    let state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_testkit(move |plan| {
            *captured_plan_for_runtime
                .lock()
                .expect("Live plan mutex should lock") = Some(plan.clone());
            Ok(ExecutionResult {
                request_id: plan.request_id.clone(),
                candidate_id: plan.candidate_id.clone(),
                status_code: 201,
                headers: std::collections::BTreeMap::from([
                    ("Content-Type".to_string(), "application/sdp".to_string()),
                    (
                        "LOCATION".to_string(),
                        format!("https://api.openai.com/v1/live/{CALL_ID}"),
                    ),
                ]),
                response_observation: None,
                body: Some(ResponseBody {
                    json_body: None,
                    body_bytes_b64: Some(
                        base64::engine::general_purpose::STANDARD
                            .encode(b"v=0\r\no=upstream-answer"),
                    ),
                }),
                telemetry: Some(ExecutionTelemetry {
                    ttfb_ms: Some(1),
                    elapsed_ms: Some(2),
                    upstream_bytes: Some(24),
                }),
                error: None,
            })
        })
        .with_data_state_for_testkit(
            GatewayDataState::with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests(
                auth_repository,
                candidate_repository,
                provider_catalog_repository,
                request_candidate_repository,
                Arc::clone(&usage_repository),
                DEVELOPMENT_ENCRYPTION_KEY,
            ),
        )
        .with_usage_runtime_for_testkit(UsageRuntimeConfig {
            enabled: true,
            ..UsageRuntimeConfig::default()
        });
    let gateway = SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start");

    let boundary = "aether-live-frontdoor";
    let offer_sdp = "v=0\r\no=client-offer";
    let session = json!({
        "model": CLIENT_MODEL,
        "instructions": "Keep this opaque",
        "future_capability": {
            "revision": 7,
            "nested": [true, {"mode": "future"}]
        }
    });
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"sdp\"\r\nContent-Type: application/sdp\r\n\r\n{offer_sdp}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"session\"\r\nContent-Type: application/json\r\n\r\n{}\r\n--{boundary}--\r\n",
        session
    );
    let response = reqwest::Client::new()
        .post(format!(
            "{}{}",
            gateway.base_url(),
            dialect.call_create_request_target()
        ))
        .header("authorization", "Bearer sk-codex-live")
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header("session-id", "client-session-live")
        .header("openai-alpha", "client-must-not-control-this")
        .body(body)
        .send()
        .await
        .expect("Codex Live call creation should complete");
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let downstream_location = dialect.call_location(CALL_ID);
    assert_eq!(
        response
            .headers()
            .get(http::header::LOCATION)
            .and_then(|value| value.to_str().ok()),
        Some(downstream_location.as_str())
    );
    assert_eq!(
        response
            .bytes()
            .await
            .expect("SDP answer should read")
            .as_ref(),
        b"v=0\r\no=upstream-answer"
    );

    let plan = captured_plan
        .lock()
        .expect("Live plan mutex should lock")
        .clone()
        .expect("Live call must reach the execution runtime");
    let url = reqwest::Url::parse(plan.url.as_str()).expect("Live call URL should parse");
    assert_eq!(url.path(), "/backend-api/codex/realtime/calls");
    assert_eq!(
        url.query_pairs().collect::<HashMap<_, _>>(),
        HashMap::from([
            ("intent".into(), "quicksilver".into()),
            ("architecture".into(), "avas".into()),
        ])
    );
    assert_eq!(plan.method, "POST");
    assert_eq!(plan.content_type.as_deref(), Some("application/json"));
    assert!(!plan.stream);
    assert!(plan.body.json_body.is_none());
    let provider_body_bytes = base64::engine::general_purpose::STANDARD
        .decode(
            plan.body
                .body_bytes_b64
                .as_deref()
                .expect("OAuth Live call must preserve the exact JSON wire bytes"),
        )
        .expect("OAuth Live JSON body should decode");
    let provider_body: serde_json::Value = serde_json::from_slice(&provider_body_bytes)
        .expect("OAuth Live call must use the JSON call contract");
    assert_eq!(provider_body["sdp"], offer_sdp);
    assert_eq!(provider_body["session"]["model"], PROVIDER_MODEL);
    assert_eq!(
        provider_body["session"]["future_capability"],
        session["future_capability"]
    );
    assert_eq!(provider_body["session"]["instructions"], "Keep this opaque");
    assert_eq!(
        plan.headers.get("openai-alpha").map(String::as_str),
        Some(dialect.alpha_header())
    );
    assert_eq!(
        plan.headers.get("originator").map(String::as_str),
        Some("codex_cli_rs")
    );
    assert_eq!(
        plan.headers.get("chatgpt-account-id").map(String::as_str),
        Some("account-live-1")
    );
    assert_eq!(
        plan.headers.get("x-openai-fedramp").map(String::as_str),
        Some("true")
    );
    let converged_session = plan
        .headers
        .get("x-session-id")
        .expect("Live must provide a converged session ID");
    assert_ne!(converged_session, "client-session-live");
    assert_eq!(plan.headers.get("thread-id"), Some(converged_session));
    uuid::Uuid::parse_str(converged_session).expect("converged session ID must be a UUID");

    let call_create_usage = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Some(usage) = usage_repository
                .find_by_request_id(plan.request_id.as_str())
                .await
                .expect("Live call-create usage read should succeed")
            {
                break usage;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("Live call-create usage should be persisted before timeout");
    assert_eq!(call_create_usage.status, "completed");
    assert_eq!(call_create_usage.billing_status, "void");
    assert_eq!(call_create_usage.status_code, Some(201));
    assert_eq!(call_create_usage.request_type.as_deref(), Some("live"));
    assert_eq!(call_create_usage.api_format.as_deref(), Some("codex:live"));
    assert_eq!(call_create_usage.model, CLIENT_MODEL);
    assert!(!call_create_usage.is_stream);
    assert!(!call_create_usage.is_websocket());
    assert_eq!(call_create_usage.websocket_transport(), None);
    assert!(!call_create_usage.usage_available());
    assert!(!call_create_usage.usage_pricing_available());
    assert_eq!(call_create_usage.total_tokens, 0);
    assert_eq!(call_create_usage.total_cost_usd, 0.0);
    assert_eq!(call_create_usage.actual_total_cost_usd, 0.0);
    assert!(call_create_usage.request_headers.is_none());
    assert!(!call_create_usage
        .request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    assert!(call_create_usage.provider_request_headers.is_none());
    assert!(!call_create_usage
        .provider_request_body
        .as_ref()
        .is_some_and(|body| body.is_present()));
    let serialized_call_create_usage =
        serde_json::to_string(&call_create_usage).expect("Live call-create usage should serialize");
    for sentinel in [
        offer_sdp,
        "Keep this opaque",
        "sk-codex-live",
        "oauth-upstream-secret",
    ] {
        assert!(!serialized_call_create_usage.contains(sentinel));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_relays_codex_live_api_key_websocket_opaquely() {
    run_codex_live_api_key_websocket_frontdoor_scenario(CodexLiveDirectTestDialect::LegacyLive)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_relays_codex_realtime_v2_api_key_websocket_opaquely() {
    run_codex_live_api_key_websocket_frontdoor_scenario(CodexLiveDirectTestDialect::RealtimeV2)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_relays_codex_realtime_v1_api_key_websocket_opaquely() {
    run_codex_live_api_key_websocket_frontdoor_scenario(CodexLiveDirectTestDialect::RealtimeV1)
        .await;
}

async fn run_codex_live_api_key_websocket_frontdoor_scenario(dialect: CodexLiveDirectTestDialect) {
    const PROVIDER_ID: &str = "provider-codex-live-api-key";
    const ENDPOINT_ID: &str = "endpoint-provider-codex-live-api-key";
    const UPSTREAM_KEY_ID: &str = "key-provider-codex-live-api-key";
    const CLIENT_MODEL: &str = "live-websocket-alias";
    const PROVIDER_MODEL: &str = "gpt-future-live-websocket";

    let (observed_tx, observed_rx) = oneshot::channel();
    let upstream_state = Arc::new(Mutex::new(Some(observed_tx)));
    let upstream = Router::new()
        .route("/v1/live", get(mock_codex_live_websocket))
        .route("/v1/realtime", get(mock_codex_live_websocket))
        .with_state(upstream_state);
    let upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");

    let mut row = sample_codex_live_candidate_row(PROVIDER_ID, CLIENT_MODEL, PROVIDER_MODEL);
    row.provider_name = "openai".to_string();
    row.provider_type = "openai".to_string();
    row.key_auth_type = "api_key".to_string();
    row.key_allowed_models = Some(vec![PROVIDER_MODEL.to_string()]);
    let candidate_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            row,
        ]));
    let mut downstream_snapshot = codex_live_snapshot(
        "gateway-key-codex-live-websocket",
        "user-codex-live-websocket",
        &[CLIENT_MODEL],
    );
    downstream_snapshot.user_allowed_providers = Some(vec!["openai".to_string()]);
    downstream_snapshot.api_key_allowed_providers = Some(vec!["openai".to_string()]);
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-codex-live-websocket")),
        downstream_snapshot,
    )]));

    let mut provider = codex_catalog_provider(PROVIDER_ID);
    provider.provider_type = "openai".to_string();
    provider.config = Some(json!({"responses_websocket": {"enabled": true}}));
    let mut endpoint = codex_live_catalog_endpoint(PROVIDER_ID, ENDPOINT_ID);
    endpoint.base_url = format!("{}/v1", upstream.base_url());
    let mut upstream_key = codex_live_catalog_key(PROVIDER_ID, UPSTREAM_KEY_ID, &[PROVIDER_MODEL]);
    upstream_key.auth_type = "api_key".to_string();
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        vec![endpoint],
        vec![upstream_key],
    ));

    let state = AppState::new()
        .expect("gateway should build")
        .with_data_state_for_testkit(
            GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                candidate_repository,
                auth_repository,
            )
            .attach_provider_catalog_repository_for_tests(provider_catalog_repository)
            .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY),
        );
    let gateway = SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start");
    let gateway_ws_base = gateway.base_url().replacen("http://", "ws://", 1);

    let mut handshake_headers = http::HeaderMap::new();
    handshake_headers.insert(
        http::header::AUTHORIZATION,
        http::HeaderValue::from_static("Bearer sk-codex-live-websocket"),
    );
    handshake_headers.insert(
        http::HeaderName::from_static("x-session-id"),
        http::HeaderValue::from_static("stable-live-session"),
    );
    handshake_headers.insert(
        http::HeaderName::from_static("openai-alpha"),
        http::HeaderValue::from_static("client-value-must-be-replaced"),
    );
    if matches!(dialect, CodexLiveDirectTestDialect::RealtimeV2) {
        handshake_headers.insert(
            http::HeaderName::from_static("originator"),
            http::HeaderValue::from_static("codex_work_desktop"),
        );
    }
    let invalid_model_response = wreq::Client::new()
        .websocket(format!(
            "{}{}?{}model={CLIENT_MODEL}&model=second-model",
            gateway_ws_base,
            dialect.public_path(),
            dialect.query_prefix(),
        ))
        .headers(handshake_headers.clone())
        .send()
        .await
        .expect("invalid Live model handshake should return an HTTP response");
    assert_eq!(
        invalid_model_response.status(),
        http::StatusCode::BAD_REQUEST
    );

    let websocket_url = format!(
        "{}{}?{}foo=bar&model={CLIENT_MODEL}&trace=1",
        gateway_ws_base,
        dialect.public_path(),
        dialect.query_prefix(),
    );
    let response = wreq::Client::new()
        .websocket(websocket_url)
        .headers(handshake_headers)
        .send()
        .await
        .expect("Codex Live gateway WebSocket handshake should complete");
    assert_eq!(response.status(), http::StatusCode::SWITCHING_PROTOCOLS);
    let mut socket = response
        .into_websocket()
        .await
        .expect("Codex Live gateway response should upgrade");

    let initial_event = json!({
        "type": "session.update",
        "session": {
            "model": CLIENT_MODEL,
            "instructions": "Relay this Live configuration"
        },
        "future_client_field": {
            "opaque": true,
            "revision": 9,
            "nested": [1, {"mode": "future"}]
        }
    });
    socket
        .send(WreqWsMessage::text(initial_event.to_string()))
        .await
        .expect("initial Live session.update should send");

    let future_event = receive_codex_live_json(&mut socket).await;
    assert_eq!(
        future_event,
        json!({
            "type": "future.live.event",
            "future_capability": {"enabled": true, "revision": 11}
        })
    );
    let turn_done = receive_codex_live_json(&mut socket).await;
    assert_eq!(
        turn_done,
        json!({
            "type": "turn.done",
            "turn": {"id": "turn-live-1"},
            "future_turn_field": "retained"
        })
    );

    let event_after_turn_done = json!({
        "type": "future.client.after_turn_done",
        "future_payload": {"still_connected": true}
    });
    socket
        .send(WreqWsMessage::text(event_after_turn_done.to_string()))
        .await
        .expect("Live socket should remain writable after turn.done");

    let observed: ObservedCodexLiveWebSocket =
        tokio::time::timeout(std::time::Duration::from_secs(2), observed_rx)
            .await
            .expect("mock upstream should observe the post-turn event before timeout")
            .expect("mock upstream observation channel should remain open");
    assert_eq!(
        observed.request_target,
        dialect.expected_upstream_target(PROVIDER_MODEL)
    );
    assert_eq!(
        observed.authorization.as_deref(),
        Some("Bearer oauth-upstream-secret")
    );
    assert_eq!(observed.alpha.as_deref(), dialect.expected_alpha());
    assert_eq!(
        observed.originator.as_deref(),
        matches!(dialect, CodexLiveDirectTestDialect::RealtimeV2).then_some("codex_work_desktop")
    );
    assert_eq!(observed.session_id.as_deref(), Some("stable-live-session"));
    let mut expected_initial_event = initial_event;
    expected_initial_event["session"]["model"] = json!(PROVIDER_MODEL);
    assert_eq!(observed.initial_event, expected_initial_event);
    assert_eq!(observed.event_after_turn_done, event_after_turn_done);

    drop(socket);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_creates_and_relays_bound_codex_live_api_key_sideband() {
    run_codex_live_api_key_sideband_frontdoor_scenario(CodexLiveWebRtcTestDialect::LegacyLive)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_creates_and_relays_bound_codex_live_api_key_realtime_calls_sideband() {
    run_codex_live_api_key_sideband_frontdoor_scenario(CodexLiveWebRtcTestDialect::Realtime).await;
}

async fn run_codex_live_api_key_sideband_frontdoor_scenario(dialect: CodexLiveWebRtcTestDialect) {
    const PROVIDER_ID: &str = "provider-codex-live-sideband";
    const ENDPOINT_ID: &str = "endpoint-provider-codex-live-sideband";
    const UPSTREAM_KEY_ID: &str = "key-provider-codex-live-sideband";
    const CLIENT_MODEL: &str = "live-sideband-alias";
    const PROVIDER_MODEL: &str = "gpt-future-live-sideband";
    const CALL_ID: &str = "rtc_live_sideband_1";

    let (sideband_observed_tx, sideband_observed_rx) = oneshot::channel();
    let upstream_state = Arc::new(Mutex::new(Some(sideband_observed_tx)));
    let upstream = Router::new()
        .route(
            "/v1/live/{call_id}",
            get(mock_codex_live_sideband_websocket),
        )
        .route("/v1/realtime", get(mock_codex_live_sideband_websocket))
        .with_state(upstream_state);
    let upstream = SpawnedServer::start(upstream)
        .await
        .expect("upstream should start");

    let captured_plan = Arc::new(Mutex::new(None::<aether_contracts::ExecutionPlan>));
    let captured_plan_for_runtime = Arc::clone(&captured_plan);
    let upstream_location = format!("{}{}", upstream.base_url(), dialect.call_location(CALL_ID));

    let mut row = sample_codex_live_candidate_row(PROVIDER_ID, CLIENT_MODEL, PROVIDER_MODEL);
    row.provider_name = "openai".to_string();
    row.provider_type = "openai".to_string();
    row.key_auth_type = "api_key".to_string();
    row.key_allowed_models = Some(vec![PROVIDER_MODEL.to_string()]);
    let candidate_repository =
        Arc::new(InMemoryMinimalCandidateSelectionReadRepository::seed(vec![
            row,
        ]));
    let mut downstream_snapshot = codex_live_snapshot(
        "gateway-key-codex-live-sideband",
        "user-codex-live-sideband",
        &[CLIENT_MODEL],
    );
    downstream_snapshot.user_allowed_providers = Some(vec!["openai".to_string()]);
    downstream_snapshot.api_key_allowed_providers = Some(vec!["openai".to_string()]);
    let auth_repository = Arc::new(InMemoryAuthApiKeySnapshotRepository::seed(vec![(
        Some(hash_api_key("sk-codex-live-sideband")),
        downstream_snapshot,
    )]));

    let mut provider = codex_catalog_provider(PROVIDER_ID);
    provider.provider_type = "openai".to_string();
    provider.config = Some(json!({"responses_websocket": {"enabled": true}}));
    let mut endpoint = codex_live_catalog_endpoint(PROVIDER_ID, ENDPOINT_ID);
    endpoint.base_url = format!("{}/v1", upstream.base_url());
    let mut upstream_key = codex_live_catalog_key(PROVIDER_ID, UPSTREAM_KEY_ID, &[PROVIDER_MODEL]);
    upstream_key.auth_type = "api_key".to_string();
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        vec![endpoint],
        vec![upstream_key],
    ));
    let state = AppState::new()
        .expect("gateway should build")
        .with_execution_runtime_sync_override_for_testkit(move |plan| {
            *captured_plan_for_runtime
                .lock()
                .expect("Live API-key plan mutex should lock") = Some(plan.clone());
            Ok(ExecutionResult {
                request_id: plan.request_id.clone(),
                candidate_id: plan.candidate_id.clone(),
                status_code: 201,
                headers: std::collections::BTreeMap::from([
                    ("content-type".to_string(), "application/sdp".to_string()),
                    ("location".to_string(), upstream_location.clone()),
                    ("x-future-live-header".to_string(), "preserved".to_string()),
                ]),
                response_observation: None,
                body: Some(ResponseBody {
                    json_body: None,
                    body_bytes_b64: Some(
                        base64::engine::general_purpose::STANDARD
                            .encode(b"v=0\r\no=api-key-upstream-answer"),
                    ),
                }),
                telemetry: Some(ExecutionTelemetry {
                    ttfb_ms: Some(1),
                    elapsed_ms: Some(2),
                    upstream_bytes: Some(34),
                }),
                error: None,
            })
        })
        .with_data_state_for_testkit(
            GatewayDataState::with_minimal_candidate_selection_and_auth_for_tests(
                candidate_repository,
                auth_repository,
            )
            .attach_provider_catalog_repository_for_tests(provider_catalog_repository)
            .with_encryption_key_for_tests(DEVELOPMENT_ENCRYPTION_KEY),
        );
    let gateway = SpawnedServer::start(build_router_with_state(state))
        .await
        .expect("gateway should start");
    let gateway_ws_base = gateway.base_url().replacen("http://", "ws://", 1);

    let sideband_path = dialect.sideband_path(CALL_ID);
    let sideband_url = format!("{gateway_ws_base}{sideband_path}");
    let mut sideband_headers = http::HeaderMap::new();
    sideband_headers.insert(
        http::header::AUTHORIZATION,
        http::HeaderValue::from_static("Bearer sk-codex-live-sideband"),
    );
    sideband_headers.insert(
        http::HeaderName::from_static("x-session-id"),
        http::HeaderValue::from_static("stable-live-sideband-session"),
    );
    let missing_binding_response = wreq::Client::new()
        .websocket(sideband_url.clone())
        .headers(sideband_headers.clone())
        .send()
        .await
        .expect("missing Live sideband binding should return an HTTP response");
    assert_eq!(
        missing_binding_response.status(),
        http::StatusCode::NOT_FOUND
    );

    let boundary = "aether-live-api-key-sideband";
    let offer_sdp = "v=0\r\no=api-key-client-offer";
    let session = json!({
        "model": CLIENT_MODEL,
        "instructions": "Preserve this API-key Live session",
        "future_session_capability": {
            "revision": 13,
            "nested": [true, {"mode": "opaque"}]
        }
    });
    let multipart_body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"sdp\"\r\nContent-Type: application/sdp\r\n\r\n{offer_sdp}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"session\"\r\nContent-Type: application/json\r\n\r\n{}\r\n--{boundary}--\r\n",
        session
    );
    let response = reqwest::Client::new()
        .post(format!(
            "{}{}",
            gateway.base_url(),
            dialect.call_create_request_target()
        ))
        .header("authorization", "Bearer sk-codex-live-sideband")
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .header("x-session-id", "stable-live-sideband-session")
        .header("openai-alpha", "client-value-must-be-replaced")
        .body(multipart_body)
        .send()
        .await
        .expect("Codex Live API-key call creation should complete");
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    assert_eq!(
        response
            .headers()
            .get(http::header::LOCATION)
            .and_then(|value| value.to_str().ok()),
        Some(dialect.call_location(CALL_ID).as_str())
    );
    assert_eq!(
        response
            .headers()
            .get("x-future-live-header")
            .and_then(|value| value.to_str().ok()),
        Some("preserved")
    );
    assert_eq!(
        response
            .bytes()
            .await
            .expect("Live API-key SDP answer should read")
            .as_ref(),
        b"v=0\r\no=api-key-upstream-answer"
    );

    let plan = captured_plan
        .lock()
        .expect("Live API-key plan mutex should lock")
        .clone()
        .expect("Live API-key call should reach execution runtime");
    let plan_url = reqwest::Url::parse(plan.url.as_str()).expect("Live API-key URL should parse");
    assert_eq!(plan_url.path(), dialect.call_create_path());
    match dialect {
        CodexLiveWebRtcTestDialect::LegacyLive => assert!(plan_url.query().is_none()),
        CodexLiveWebRtcTestDialect::Realtime => assert_eq!(
            plan_url.query_pairs().collect::<HashMap<_, _>>(),
            HashMap::from([
                ("intent".into(), "quicksilver".into()),
                ("architecture".into(), "avas".into()),
            ])
        ),
    }
    assert_eq!(plan.method, "POST");
    assert!(!plan.stream);
    assert!(plan
        .content_type
        .as_deref()
        .is_some_and(|value| value.starts_with("multipart/form-data; boundary=")));
    assert!(plan.body.json_body.is_none());
    let provider_multipart = base64::engine::general_purpose::STANDARD
        .decode(
            plan.body
                .body_bytes_b64
                .as_deref()
                .expect("API-key Live call should preserve multipart wire bytes"),
        )
        .expect("provider multipart body should decode");
    let provider_multipart =
        String::from_utf8(provider_multipart).expect("provider multipart should be UTF-8");
    assert!(provider_multipart.contains(offer_sdp));
    assert!(provider_multipart.contains(PROVIDER_MODEL));
    assert!(!provider_multipart.contains(CLIENT_MODEL));
    assert!(provider_multipart.contains("future_session_capability"));
    assert_eq!(
        plan.headers.get("authorization").map(String::as_str),
        Some("Bearer oauth-upstream-secret")
    );
    assert_eq!(
        plan.headers.get("openai-alpha").map(String::as_str),
        Some(dialect.alpha_header())
    );
    assert_eq!(
        plan.headers.get("x-session-id").map(String::as_str),
        Some("stable-live-sideband-session")
    );
    assert_eq!(
        plan.headers.get("accept").map(String::as_str),
        Some("application/sdp")
    );

    let sideband_response = wreq::Client::new()
        .websocket(sideband_url)
        .headers(sideband_headers.clone())
        .send()
        .await
        .expect("Codex Live sideband handshake should complete");
    assert_eq!(
        sideband_response.status(),
        http::StatusCode::SWITCHING_PROTOCOLS
    );
    let mut sideband = sideband_response
        .into_websocket()
        .await
        .expect("Codex Live sideband response should upgrade");

    // The client deliberately sends nothing before this receive. If sideband
    // incorrectly reused the direct-WebSocket session.update bootstrap, this
    // event could not arrive.
    let ready_event = receive_codex_live_json(&mut sideband).await;
    assert_eq!(
        ready_event,
        json!({
            "type": "future.sideband.ready",
            "future_capability": {"opaque": true, "revision": 17}
        })
    );
    let conflicting_response = wreq::Client::new()
        .websocket(format!(
            "{gateway_ws_base}{}",
            dialect.sideband_path(CALL_ID)
        ))
        .headers(sideband_headers)
        .send()
        .await
        .expect("duplicate Live sideband attachment should return an HTTP response");
    assert_eq!(conflicting_response.status(), http::StatusCode::CONFLICT);

    let opaque_command = json!({
        "type": "future.sideband.command",
        "future_payload": {"without_session_update": true}
    });
    sideband
        .send(WreqWsMessage::text(opaque_command.to_string()))
        .await
        .expect("opaque sideband command should send without session.update");
    let sideband_session_update = json!({
        "type": "session.update",
        "session": {
            "model": "untrusted-client-model",
            "future_session_field": {"opaque": true}
        },
        "future_event_field": [1, 2, 3]
    });
    sideband
        .send(WreqWsMessage::text(sideband_session_update.to_string()))
        .await
        .expect("sideband session.update should send after an opaque frame");

    let observed: ObservedCodexLiveSideband =
        tokio::time::timeout(std::time::Duration::from_secs(2), sideband_observed_rx)
            .await
            .expect("mock sideband should observe the opaque command before timeout")
            .expect("mock sideband observation channel should remain open");
    assert_eq!(observed.request_target, sideband_path);
    assert_eq!(
        observed.authorization.as_deref(),
        Some("Bearer oauth-upstream-secret")
    );
    assert_eq!(observed.alpha.as_deref(), Some(dialect.alpha_header()));
    assert_eq!(
        observed.session_id.as_deref(),
        Some("stable-live-sideband-session")
    );
    assert_eq!(observed.first_client_event, opaque_command);
    let mut expected_sideband_session_update = sideband_session_update;
    expected_sideband_session_update["session"]["model"] = json!(PROVIDER_MODEL);
    assert_eq!(observed.session_update, expected_sideband_session_update);

    drop(sideband);
}
