//! Fixtures and protocol-aware upstream mocks shared by the frontdoor AI
//! integration scenarios.
//!
//! These were copied out of the gateway's private `#[cfg(test)]`
//! `frontdoor/ai` module so the scenarios can run against the public `testkit`
//! surface. App-independent fixtures come from `aether_gateway_fixtures`; the
//! WebSocket mocks stay here because the relay scenarios need a real upstream
//! socket, while the execution runtime itself is scripted through the public
//! testkit closures (no `/v1/execute` HTTP mock).

#![allow(dead_code)] // every integration target links only part of this module

use std::collections::HashMap;
use std::future::pending;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use aether_contracts::{ExecutionResult, ExecutionTelemetry, ResponseBody};
use aether_data::DataLayerError;
use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::candidate_selection::{
    MinimalCandidateSelectionReadRepository, StoredMinimalCandidateSelectionRow,
    StoredPoolKeyCandidateRowsByKeyIdsQuery, StoredPoolKeyCandidateRowsQuery,
    StoredProviderModelMapping,
};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_gateway_fixtures::{seal_catalog_api_key, ts};
use async_trait::async_trait;
use axum::extract::ws::{Message as AxumWsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, Uri};
use axum::response::IntoResponse;
use futures_util::StreamExt;
use serde_json::json;
use tokio::sync::oneshot;

/// Plaintext loopback socket the integration client helper dials.
pub type GatewayWebSocket = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

/// A gateway WebSocket handshake result.
///
/// Accepted upgrades expose the socket; HTTP-level rejections keep the status
/// so a scenario can assert that the gateway answered with a regular response.
pub struct GatewayWebSocketHandshake {
    status: axum::http::StatusCode,
    socket: Option<GatewayWebSocket>,
}

impl GatewayWebSocketHandshake {
    pub fn status(&self) -> axum::http::StatusCode {
        self.status
    }

    pub fn into_websocket(self) -> Option<GatewayWebSocket> {
        self.socket
    }
}

/// Drives the gateway's public WebSocket surface the way a client would.
pub async fn connect_gateway_websocket(
    url: &str,
    headers: axum::http::HeaderMap,
) -> GatewayWebSocketHandshake {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let uri: Uri = url
        .parse()
        .expect("gateway WebSocket URL should parse as an HTTP URI");
    assert_eq!(
        uri.scheme_str(),
        Some("ws"),
        "integration helper only dials plaintext loopback gateways"
    );
    let host = uri
        .host()
        .expect("gateway WebSocket URL should have a host");
    let port = uri.port_u16().unwrap_or(80);
    let address = if host.starts_with('[') {
        format!("{host}:{port}")
    } else if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("gateway WebSocket listener should accept the connection");
    let mut request = <&str as IntoClientRequest>::into_client_request(url)
        .expect("gateway WebSocket URL should build a handshake request");
    for (name, value) in headers.iter() {
        request.headers_mut().append(name.clone(), value.clone());
    }
    match tokio_tungstenite::client_async_with_config(
        request,
        stream,
        Some(tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()),
    )
    .await
    {
        Ok((socket, response)) => GatewayWebSocketHandshake {
            status: response.status(),
            socket: Some(socket),
        },
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => GatewayWebSocketHandshake {
            status: response.status(),
            socket: None,
        },
        Err(error) => panic!("gateway WebSocket handshake failed: {error}"),
    }
}

/// Hex SHA-256 of an API key, as the API-key record stores it.
pub fn hash_api_key(value: &str) -> String {
    aether_gateway_fixtures::sha256_hex(value)
}

/// Wait for a condition that a background task satisfies.
pub async fn wait_until(timeout_ms: u64, mut predicate: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        if predicate() {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met within {}ms",
            timeout_ms
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// Auth snapshot with no provider/format/model restrictions; the models
/// scenarios assert the local list/detail routes rather than authorization.
pub fn unrestricted_models_snapshot(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    StoredAuthApiKeySnapshot::new(
        user_id.to_string(),
        "alice".to_string(),
        Some("alice@example.com".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        None,
        None,
        None,
        api_key_id.to_string(),
        Some("default".to_string()),
        true,
        false,
        false,
        Some(10),
        Some(5),
        Some(ts(4_102_444_800)),
        None,
        None,
        None,
    )
    .expect("snapshot should build")
}

/// Auth snapshot that only speaks the Codex models client surface.
pub fn codex_models_snapshot(
    api_key_id: &str,
    user_id: &str,
    allowed_models: &[&str],
) -> StoredAuthApiKeySnapshot {
    StoredAuthApiKeySnapshot::new(
        user_id.to_string(),
        "alice".to_string(),
        Some("alice@example.com".to_string()),
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        Some(json!(["codex"])),
        Some(json!(["openai:responses"])),
        Some(json!(allowed_models)),
        api_key_id.to_string(),
        Some("codex-models".to_string()),
        true,
        false,
        false,
        Some(10),
        Some(5),
        Some(ts(4_102_444_800)),
        Some(json!(["codex"])),
        Some(json!(["openai:responses"])),
        Some(json!(allowed_models)),
    )
    .expect("Codex models auth snapshot should build")
}

/// Auth snapshot that only speaks the Codex Live API format.
pub fn codex_live_snapshot(
    api_key_id: &str,
    user_id: &str,
    allowed_models: &[&str],
) -> StoredAuthApiKeySnapshot {
    let mut snapshot = codex_models_snapshot(api_key_id, user_id, allowed_models);
    snapshot.user_allowed_api_formats = Some(vec!["codex:live".to_string()]);
    snapshot.api_key_allowed_api_formats = Some(vec!["codex:live".to_string()]);
    snapshot
}

/// One candidate row for the public models scenarios.
pub fn sample_models_candidate_row(
    provider_id: &str,
    provider_name: &str,
    api_format: &str,
    global_model_name: &str,
    provider_priority: i32,
) -> StoredMinimalCandidateSelectionRow {
    StoredMinimalCandidateSelectionRow {
        provider_id: provider_id.to_string(),
        provider_name: provider_name.to_string(),
        provider_type: "custom".to_string(),
        provider_priority,
        provider_is_active: true,
        endpoint_id: format!("endpoint-{provider_id}"),
        endpoint_api_format: api_format.to_string(),
        endpoint_api_family: Some("openai".to_string()),
        endpoint_kind: Some("chat".to_string()),
        endpoint_is_active: true,
        key_id: format!("key-{provider_id}"),
        key_name: "prod".to_string(),
        key_auth_type: "api_key".to_string(),
        key_is_active: true,
        key_api_formats: Some(vec![api_format.to_string()]),
        key_allowed_models: None,
        key_capabilities: None,
        key_internal_priority: 50,
        key_global_priority_by_format: None,
        model_id: format!("model-{provider_id}-{global_model_name}"),
        global_model_id: format!("global-{global_model_name}"),
        global_model_name: global_model_name.to_string(),
        global_model_mappings: None,
        global_model_supports_streaming: Some(true),
        model_provider_model_name: global_model_name.to_string(),
        model_provider_model_mappings: Some(vec![StoredProviderModelMapping {
            name: global_model_name.to_string(),
            priority: 1,
            api_formats: Some(vec![api_format.to_string()]),
            endpoint_ids: None,
            operations: None,
        }]),
        model_supports_streaming: Some(true),
        model_is_active: true,
        model_is_available: true,
    }
}

pub fn sample_codex_models_candidate_row(
    provider_id: &str,
    global_model_name: &str,
    source_model_name: &str,
) -> StoredMinimalCandidateSelectionRow {
    let mut row = sample_models_candidate_row(
        provider_id,
        "codex",
        "openai:responses",
        global_model_name,
        10,
    );
    row.provider_type = "codex".to_string();
    row.key_auth_type = "oauth".to_string();
    row.model_provider_model_name = source_model_name.to_string();
    row.model_provider_model_mappings = Some(vec![StoredProviderModelMapping {
        name: source_model_name.to_string(),
        priority: 1,
        api_formats: Some(vec!["openai:responses".to_string()]),
        endpoint_ids: None,
        operations: None,
    }]);
    row
}

pub fn sample_codex_live_candidate_row(
    provider_id: &str,
    global_model_name: &str,
    source_model_name: &str,
) -> StoredMinimalCandidateSelectionRow {
    let mut row =
        sample_codex_models_candidate_row(provider_id, global_model_name, source_model_name);
    row.endpoint_api_format = "codex:live".to_string();
    row.endpoint_api_family = Some("codex".to_string());
    row.endpoint_kind = Some("live".to_string());
    row.key_api_formats = Some(vec!["codex:live".to_string()]);
    if let Some(mappings) = row.model_provider_model_mappings.as_mut() {
        for mapping in mappings {
            mapping.api_formats = Some(vec!["codex:live".to_string()]);
        }
    }
    row
}

/// A catalog card with every field the gateway knows plus fields it must pass
/// through opaquely.
pub fn complete_codex_model_card(source_model_name: &str) -> serde_json::Value {
    json!({
        "id": source_model_name,
        "api_formats": ["openai:responses"],
        "slug": source_model_name,
        "display_name": "GPT-5.6-Sol",
        "description": "Frontier coding model",
        "default_reasoning_level": "low",
        "supported_reasoning_levels": [
            {"effort": "low", "description": "Low"},
            {"effort": "medium", "description": "Medium"},
            {"effort": "high", "description": "High"},
            {"effort": "xhigh", "description": "XHigh"},
            {"effort": "max", "description": "Max"},
            {"effort": "ultra", "description": "Ultra"}
        ],
        "shell_type": "shell_command",
        "visibility": "list",
        "supported_in_api": true,
        "priority": 1,
        "availability_nux": null,
        "upgrade": null,
        "base_instructions": "Use the current Codex instructions.",
        "model_messages": null,
        "available_in_plans": ["plus", "pro"],
        "support_verbosity": true,
        "default_verbosity": "low",
        "apply_patch_tool_type": "freeform",
        "truncation_policy": {"mode": "tokens", "limit": 10000},
        "supports_parallel_tool_calls": true,
        "experimental_supported_tools": [],
        "minimal_client_version": "0.144.0",
        "future_capability": {"enabled": true}
    })
}

pub fn codex_catalog_provider(provider_id: &str) -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        provider_id.to_string(),
        "codex".to_string(),
        Some("https://chatgpt.com".to_string()),
        "codex".to_string(),
    )
    .expect("Codex provider should build")
}

pub fn codex_catalog_endpoint(
    provider_id: &str,
    endpoint_id: &str,
) -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        endpoint_id.to_string(),
        provider_id.to_string(),
        "openai:responses".to_string(),
        Some("openai".to_string()),
        Some("responses".to_string()),
        true,
    )
    .expect("Codex endpoint should build")
    .with_transport_fields(
        "https://chatgpt.example/backend-api/codex".to_string(),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .expect("Codex endpoint transport should build")
}

pub fn codex_live_catalog_endpoint(
    provider_id: &str,
    endpoint_id: &str,
) -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        endpoint_id.to_string(),
        provider_id.to_string(),
        "codex:live".to_string(),
        Some("codex".to_string()),
        Some("live".to_string()),
        true,
    )
    .expect("Codex Live endpoint should build")
    .with_transport_fields(
        "https://chatgpt.example/backend-api/codex".to_string(),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .expect("Codex Live endpoint transport should build")
}

pub fn codex_catalog_key(
    provider_id: &str,
    key_id: &str,
    allowed_models: &[&str],
) -> StoredProviderCatalogKey {
    let mut key = StoredProviderCatalogKey::new(
        key_id.to_string(),
        provider_id.to_string(),
        "manual".to_string(),
        "bearer".to_string(),
        None,
        true,
    )
    .expect("Codex key should build")
    .with_transport_fields(
        Some(json!(["openai:responses"])),
        seal_catalog_api_key(provider_id, key_id, "oauth-upstream-secret"),
        None,
        None,
        None,
        Some(json!(allowed_models)),
        None,
        None,
        None,
    )
    .expect("Codex key transport should build");
    key.auto_fetch_models = false;
    key.locked_models = Some(json!(["manual-locked-model"]));
    key.model_include_patterns = Some(json!(["gpt-future-*"]));
    key.model_exclude_patterns = Some(json!(["gpt-future-denied"]));
    key
}

pub fn codex_live_catalog_key(
    provider_id: &str,
    key_id: &str,
    allowed_models: &[&str],
) -> StoredProviderCatalogKey {
    let mut key = codex_catalog_key(provider_id, key_id, allowed_models);
    key.api_formats = Some(json!(["codex:live"]));
    key
}

pub fn codex_catalog_execution_result(
    plan: &aether_contracts::ExecutionPlan,
    status_code: u16,
    body: serde_json::Value,
    etag: Option<&str>,
) -> ExecutionResult {
    let mut headers = std::collections::BTreeMap::from([(
        "content-type".to_string(),
        "application/json".to_string(),
    )]);
    if let Some(etag) = etag {
        headers.insert("ETag".to_string(), etag.to_string());
    }
    ExecutionResult {
        request_id: plan.request_id.clone(),
        candidate_id: plan.candidate_id.clone(),
        status_code,
        headers,
        response_observation: None,
        body: Some(ResponseBody {
            json_body: Some(body),
            body_bytes_b64: None,
        }),
        telemetry: Some(ExecutionTelemetry {
            ttfb_ms: Some(1),
            elapsed_ms: Some(2),
            upstream_bytes: None,
        }),
        error: None,
    }
}

/// Candidate reader whose queries never resolve, so the route must apply its
/// local model-list wait budget instead of proxying.
pub struct PendingMinimalCandidateSelectionReadRepository;

impl PendingMinimalCandidateSelectionReadRepository {
    async fn pending_rows(
        &self,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        pending::<Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError>>().await
    }
}

#[async_trait]
impl MinimalCandidateSelectionReadRepository for PendingMinimalCandidateSelectionReadRepository {
    async fn list_for_exact_api_format(
        &self,
        _api_format: &str,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        self.pending_rows().await
    }

    async fn list_for_exact_api_format_and_global_model(
        &self,
        _api_format: &str,
        _global_model_name: &str,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        self.pending_rows().await
    }

    async fn list_for_exact_api_format_and_requested_model(
        &self,
        _api_format: &str,
        _requested_model_name: &str,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        self.pending_rows().await
    }

    async fn list_pool_key_rows_for_group(
        &self,
        _query: &StoredPoolKeyCandidateRowsQuery,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        self.pending_rows().await
    }

    async fn list_pool_key_rows_for_group_key_ids(
        &self,
        _query: &StoredPoolKeyCandidateRowsByKeyIdsQuery,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        self.pending_rows().await
    }
}

/// Candidate reader with a local per-format cache, so a scenario can flip the
/// row inactive and verify the gateway only observes it after invalidation.
pub struct CachedToggleMinimalCandidateSelectionReadRepository {
    row: StoredMinimalCandidateSelectionRow,
    active: AtomicBool,
    cached_rows_by_api_format: Mutex<HashMap<String, Vec<StoredMinimalCandidateSelectionRow>>>,
}

impl CachedToggleMinimalCandidateSelectionReadRepository {
    pub fn new(row: StoredMinimalCandidateSelectionRow) -> Self {
        Self {
            row,
            active: AtomicBool::new(true),
            cached_rows_by_api_format: Mutex::new(HashMap::new()),
        }
    }

    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::SeqCst);
    }

    fn rows_for_api_format(&self, api_format: &str) -> Vec<StoredMinimalCandidateSelectionRow> {
        let api_format = api_format.trim().to_string();
        let mut cached = self
            .cached_rows_by_api_format
            .lock()
            .expect("candidate row cache lock");
        if let Some(rows) = cached.get(&api_format) {
            return rows.clone();
        }

        let rows = if self.active.load(Ordering::SeqCst)
            && self
                .row
                .endpoint_api_format
                .eq_ignore_ascii_case(&api_format)
        {
            vec![self.row.clone()]
        } else {
            Vec::new()
        };
        cached.insert(api_format, rows.clone());
        rows
    }
}

#[async_trait]
impl MinimalCandidateSelectionReadRepository
    for CachedToggleMinimalCandidateSelectionReadRepository
{
    fn clear_local_cache(&self) {
        self.cached_rows_by_api_format
            .lock()
            .expect("candidate row cache lock")
            .clear();
    }

    async fn list_for_exact_api_format(
        &self,
        api_format: &str,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        Ok(self.rows_for_api_format(api_format))
    }

    async fn list_for_exact_api_format_and_global_model(
        &self,
        api_format: &str,
        global_model_name: &str,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        Ok(self
            .rows_for_api_format(api_format)
            .into_iter()
            .filter(|row| row.global_model_name == global_model_name)
            .collect())
    }

    async fn list_for_exact_api_format_and_requested_model(
        &self,
        api_format: &str,
        requested_model_name: &str,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        Ok(self
            .rows_for_api_format(api_format)
            .into_iter()
            .filter(|row| row.global_model_name == requested_model_name)
            .collect())
    }

    async fn list_pool_key_rows_for_group(
        &self,
        _query: &StoredPoolKeyCandidateRowsQuery,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        Ok(Vec::new())
    }

    async fn list_pool_key_rows_for_group_key_ids(
        &self,
        _query: &StoredPoolKeyCandidateRowsByKeyIdsQuery,
    ) -> Result<Vec<StoredMinimalCandidateSelectionRow>, DataLayerError> {
        Ok(Vec::new())
    }
}

#[derive(Debug)]
pub struct ObservedOpenAiRealtimeWebSocket {
    pub request_target: String,
    pub authorization: Option<String>,
    pub route_header: Option<String>,
    pub session_update: serde_json::Value,
    pub audio_append: serde_json::Value,
    pub binary_frame: Vec<u8>,
}

type OpenAiRealtimeObservation =
    Arc<Mutex<Option<oneshot::Sender<ObservedOpenAiRealtimeWebSocket>>>>;

pub async fn mock_openai_realtime_websocket(
    State(observed): State<OpenAiRealtimeObservation>,
    uri: Uri,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> axum::response::Response {
    if uri
        .query()
        .is_some_and(|query| query.split('&').any(|pair| pair == "upstream_reject=1"))
    {
        return axum::http::StatusCode::UNAUTHORIZED.into_response();
    }
    let request_target = uri.to_string();
    let authorization = headers
        .get(http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let route_header = headers
        .get("x-upstream-realtime-route")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    ws.on_upgrade(move |mut socket| async move {
        let session_update = receive_axum_live_json(&mut socket).await;
        let audio_append = receive_axum_live_json(&mut socket).await;
        let binary_frame =
            match tokio::time::timeout(std::time::Duration::from_secs(2), socket.recv())
                .await
                .expect("mock Realtime upstream should receive binary frame before timeout")
                .expect("mock Realtime upstream should remain open")
                .expect("mock Realtime binary frame should be readable")
            {
                AxumWsMessage::Binary(data) => data.to_vec(),
                other => panic!("mock Realtime upstream expected binary frame, got {other:?}"),
            };

        socket
            .send(AxumWsMessage::Text(
                json!({
                    "type": "response.audio.delta",
                    "delta": "BQYHCA==",
                    "future_server_field": {"opaque": true, "revision": 29}
                })
                .to_string()
                .into(),
            ))
            .await
            .expect("mock Realtime audio delta should send");
        socket
            .send(AxumWsMessage::Binary(vec![9, 8, 7].into()))
            .await
            .expect("mock Realtime binary response should send");
        socket
            .send(AxumWsMessage::Text(
                json!({
                    "type": "response.done",
                    "future_done_field": {"opaque": true},
                    "response": {
                        "id": "resp_realtime_frontdoor",
                        "usage": {
                            "input_tokens": 12,
                            "output_tokens": 7,
                            "total_tokens": 19,
                            "input_token_details": {"cached_tokens": 4, "audio_tokens": 5},
                            "output_token_details": {"audio_tokens": 3}
                        }
                    }
                })
                .to_string()
                .into(),
            ))
            .await
            .expect("mock Realtime response.done should send");
        socket
            .send(AxumWsMessage::Close(None))
            .await
            .expect("mock Realtime close should send");

        if let Some(sender) = observed
            .lock()
            .expect("mock Realtime observation mutex should lock")
            .take()
        {
            let _ = sender.send(ObservedOpenAiRealtimeWebSocket {
                request_target,
                authorization,
                route_header,
                session_update,
                audio_append,
                binary_frame,
            });
        }
    })
    .into_response()
}

pub async fn receive_realtime_message(
    socket: &mut GatewayWebSocket,
) -> tokio_tungstenite::tungstenite::Message {
    tokio::time::timeout(std::time::Duration::from_secs(2), socket.next())
        .await
        .expect("Realtime gateway should send a frame before timeout")
        .expect("Realtime gateway socket should remain open")
        .expect("Realtime gateway frame should be readable")
}

#[derive(Debug)]
pub struct ObservedCodexLiveWebSocket {
    pub request_target: String,
    pub authorization: Option<String>,
    pub alpha: Option<String>,
    pub originator: Option<String>,
    pub session_id: Option<String>,
    pub initial_event: serde_json::Value,
    pub event_after_turn_done: serde_json::Value,
}

#[derive(Debug, Clone, Copy)]
pub enum CodexLiveDirectTestDialect {
    LegacyLive,
    RealtimeV1,
    RealtimeV2,
}

impl CodexLiveDirectTestDialect {
    pub fn public_path(self) -> &'static str {
        match self {
            Self::LegacyLive => "/v1/live",
            Self::RealtimeV1 | Self::RealtimeV2 => "/v1/realtime",
        }
    }

    pub fn query_prefix(self) -> &'static str {
        match self {
            Self::RealtimeV1 => "intent=quicksilver&",
            Self::LegacyLive | Self::RealtimeV2 => "",
        }
    }

    pub fn expected_upstream_target(self, provider_model: &str) -> String {
        match self {
            Self::LegacyLive => format!("/v1/live?model={provider_model}"),
            Self::RealtimeV1 => {
                format!("/v1/realtime?intent=quicksilver&model={provider_model}")
            }
            Self::RealtimeV2 => format!("/v1/realtime?model={provider_model}"),
        }
    }

    pub fn expected_alpha(self) -> Option<&'static str> {
        match self {
            Self::LegacyLive => Some("quicksilver=v2"),
            Self::RealtimeV1 => Some("quicksilver=v1"),
            Self::RealtimeV2 => None,
        }
    }
}

#[derive(Debug)]
pub struct ObservedCodexLiveSideband {
    pub request_target: String,
    pub authorization: Option<String>,
    pub alpha: Option<String>,
    pub session_id: Option<String>,
    pub first_client_event: serde_json::Value,
    pub session_update: serde_json::Value,
}

#[derive(Debug, Clone, Copy)]
pub enum CodexLiveWebRtcTestDialect {
    LegacyLive,
    Realtime,
}

impl CodexLiveWebRtcTestDialect {
    pub fn call_create_path(self) -> &'static str {
        match self {
            Self::LegacyLive => "/v1/live",
            Self::Realtime => "/v1/realtime/calls",
        }
    }

    pub fn call_location(self, call_id: &str) -> String {
        format!("{}/{call_id}", self.call_create_path())
    }

    pub fn call_create_request_target(self) -> &'static str {
        match self {
            Self::LegacyLive => "/v1/live",
            Self::Realtime => "/v1/realtime/calls?intent=quicksilver&architecture=avas",
        }
    }

    pub fn alpha_header(self) -> &'static str {
        match self {
            Self::LegacyLive => "quicksilver=v2",
            Self::Realtime => "quicksilver=v1",
        }
    }

    pub fn sideband_path(self, call_id: &str) -> String {
        match self {
            Self::LegacyLive => format!("/v1/live/{call_id}"),
            Self::Realtime => format!("/v1/realtime?intent=quicksilver&call_id={call_id}"),
        }
    }
}

type CodexLiveWebSocketObservation =
    Arc<Mutex<Option<oneshot::Sender<ObservedCodexLiveWebSocket>>>>;
type CodexLiveSidebandObservation = Arc<Mutex<Option<oneshot::Sender<ObservedCodexLiveSideband>>>>;

pub async fn mock_codex_live_websocket(
    State(observed): State<CodexLiveWebSocketObservation>,
    uri: Uri,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let request_target = uri.to_string();
    let authorization = headers
        .get(http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let alpha = headers
        .get("openai-alpha")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let originator = headers
        .get("originator")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let session_id = headers
        .get("x-session-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    ws.on_upgrade(move |mut socket| async move {
        let initial_event = receive_axum_live_json(&mut socket).await;
        socket
            .send(AxumWsMessage::Text(
                json!({
                    "type": "future.live.event",
                    "future_capability": {"enabled": true, "revision": 11}
                })
                .to_string()
                .into(),
            ))
            .await
            .expect("mock upstream future event should send");
        socket
            .send(AxumWsMessage::Text(
                json!({
                    "type": "turn.done",
                    "turn": {"id": "turn-live-1"},
                    "future_turn_field": "retained"
                })
                .to_string()
                .into(),
            ))
            .await
            .expect("mock upstream turn.done should send");
        let event_after_turn_done = receive_axum_live_json(&mut socket).await;
        let observation = ObservedCodexLiveWebSocket {
            request_target,
            authorization,
            alpha,
            originator,
            session_id,
            initial_event,
            event_after_turn_done,
        };
        if let Some(sender) = observed
            .lock()
            .expect("mock upstream observation mutex should lock")
            .take()
        {
            let _ = sender.send(observation);
        }
    })
}

pub async fn mock_codex_live_sideband_websocket(
    State(observed): State<CodexLiveSidebandObservation>,
    uri: Uri,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let request_target = uri.to_string();
    let authorization = headers
        .get(http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let alpha = headers
        .get("openai-alpha")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let session_id = headers
        .get("x-session-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    ws.on_upgrade(move |mut socket| async move {
        socket
            .send(AxumWsMessage::Text(
                json!({
                    "type": "future.sideband.ready",
                    "future_capability": {"opaque": true, "revision": 17}
                })
                .to_string()
                .into(),
            ))
            .await
            .expect("mock upstream sideband ready event should send");
        let first_client_event = receive_axum_live_json(&mut socket).await;
        let session_update = receive_axum_live_json(&mut socket).await;
        let observation = ObservedCodexLiveSideband {
            request_target,
            authorization,
            alpha,
            session_id,
            first_client_event,
            session_update,
        };
        if let Some(sender) = observed
            .lock()
            .expect("mock sideband observation mutex should lock")
            .take()
        {
            let _ = sender.send(observation);
        }
    })
}

pub async fn receive_axum_live_json(socket: &mut WebSocket) -> serde_json::Value {
    let message = tokio::time::timeout(std::time::Duration::from_secs(2), socket.recv())
        .await
        .expect("mock upstream should receive a Live event before timeout")
        .expect("mock upstream socket should remain open")
        .expect("mock upstream Live frame should be readable");
    match message {
        AxumWsMessage::Text(text) => {
            serde_json::from_str(text.as_str()).expect("mock upstream Live event should be JSON")
        }
        other => panic!("mock upstream expected text Live event, got {other:?}"),
    }
}

pub async fn receive_codex_live_json(socket: &mut GatewayWebSocket) -> serde_json::Value {
    let message = tokio::time::timeout(std::time::Duration::from_secs(2), socket.next())
        .await
        .expect("Codex Live gateway should send an event before timeout")
        .expect("Codex Live gateway socket should remain open")
        .expect("Codex Live gateway frame should be readable");
    match message {
        tokio_tungstenite::tungstenite::Message::Text(text) => serde_json::from_str(text.as_str())
            .expect("Codex Live gateway text event should be JSON"),
        other => panic!("Codex Live gateway expected text event, got {other:?}"),
    }
}

/// The upstream observation channels are single-use, so each WebSocket mock
/// takes the sender when it finishes its handshake script.
pub fn observation_channel<T>() -> (oneshot::Sender<T>, oneshot::Receiver<T>) {
    oneshot::channel()
}
