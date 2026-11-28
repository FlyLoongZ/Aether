//! Fixtures shared by the migrated `ai_execute` integration scenarios.
//!
//! These helpers used to live in the gateway's private `#[cfg(test)]`
//! `tests::ai_execute` module. The app-independent fixtures now come from
//! `aether_gateway_fixtures`; this module only keeps the adapters that bind
//! them to the public `testkit` surface (`SpawnedServer`, `AppState` data-state
//! builders) plus the two execution-runtime fixture helpers that several
//! scenarios share.

#![allow(dead_code)] // every integration target links only part of this module
#![allow(unused_imports)]

use std::sync::Arc;
use std::time::Duration;

use aether_contracts::headers::{
    DEPENDENCY_REASON_HEADER, EXECUTION_PATH_HEADER, LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER,
    TRACE_ID_HEADER,
};
use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus, StoredRequestCandidate,
};
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogProvider;
use aether_data_contracts::repository::proxy_nodes::StoredProxyNode;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::proxy_nodes::InMemoryProxyNodeRepository;
use aether_testkit::SpawnedServer;
use axum::Router;

pub use aether_gateway_fixtures::{
    encode_event_frame, header_string, minimal_candidate_row, payload_string, provider_catalog_key,
    sample_auth_snapshot, sample_auth_snapshot_claude, sample_auth_snapshot_kiro,
    sample_auth_snapshot_openai_gemini, sample_auth_snapshot_with, seal_catalog_api_key,
    seal_catalog_auth_config, ts, CandidateRowSpec, CatalogKeySpec, LocalOpenAiSpec,
};
pub use aether_gateway_fixtures::{
    local_openai_auth_snapshot, local_openai_candidate_row, local_openai_endpoint,
    local_openai_key, local_openai_provider,
};

/// Execution-path marker the gateway writes for the in-process sync runtime.
pub const EXECUTION_PATH_EXECUTION_RUNTIME_SYNC: &str = "execution_runtime_sync";
/// Execution-path marker the gateway writes for the scripted stream runtime.
pub const EXECUTION_PATH_EXECUTION_RUNTIME_STREAM: &str = "execution_runtime_stream";

/// Hex SHA-256 of an API key, as the API-key record stores it.
pub fn hash_api_key(value: &str) -> String {
    aether_gateway_fixtures::sha256_hex(value)
}

/// Spawn the real gateway router on a loopback port.
///
/// Keeps the migrated bodies' `(url, handle)` destructuring; the returned
/// [`SpawnedServer`] stops the server on drop.
pub async fn start_server(router: Router) -> (String, SpawnedServer) {
    let server = SpawnedServer::start(router)
        .await
        .expect("test server should start");
    (server.base_url().to_string(), server)
}

/// Wait for a condition that a background task satisfies.
pub async fn wait_until(timeout_ms: u64, mut predicate: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        if predicate() {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met within {}ms",
            timeout_ms
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Drop the SSE keepalive comments the stream layer inserts between frames.
pub fn strip_sse_keepalive_comments(body: &str) -> String {
    body.replace(": aether-keepalive\n\n", "")
}

/// Read the next chunk that is not the stream layer's keepalive comment.
pub async fn next_non_keepalive_chunk(response: &mut reqwest::Response) -> axum::body::Bytes {
    loop {
        let chunk = response
            .chunk()
            .await
            .expect("chunk should read")
            .expect("chunk should exist");
        if chunk.as_ref() != b": aether-keepalive\n\n" {
            return chunk;
        }
    }
}

/// Build the real proxy-node repository used by execution-runtime fixtures.
///
/// Production proxy resolution deliberately fails closed when a configured
/// node id is missing or stale. These tests exercise the resolved-node path,
/// so each fixture must seed an online manual node just as deployment state
/// would. Manual nodes do not need a password when the configured URL has no
/// credentials.
pub fn ai_execute_proxy_node_repository<I, S>(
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
            format!("ai-execute-{node_id}"),
            "127.0.0.1".to_string(),
            1,
            "online".to_string(),
        )
        .expect("ai_execute proxy node should build")
        .with_manual_proxy_fields(Some("http://127.0.0.1:1".to_string()), None, None)
        .with_node_generation(format!("ai-execute-generation-{node_id}"))
    });
    Arc::new(InMemoryProxyNodeRepository::seed(nodes))
}

/// Add a test-only non-retryable status rule to a provider fixture.
///
/// Execution-runtime error fixtures represent a single upstream response. A
/// `429` is normally retryable by the production policy, so without an
/// explicit stop rule the candidate loop would consume the fixture and return
/// a synthetic 503 instead of the upstream error the test is exercising.
pub fn ai_execute_provider_stop_on_status_code(
    mut provider: StoredProviderCatalogProvider,
    status_code: u16,
) -> StoredProviderCatalogProvider {
    let mut config = provider
        .config
        .take()
        .unwrap_or_else(|| serde_json::json!({}));
    let object = config
        .as_object_mut()
        .expect("provider test config should be a JSON object");
    let rules = object
        .entry("failover_rules".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let rules_object = rules
        .as_object_mut()
        .expect("provider failover_rules test config should be a JSON object");
    let statuses = rules_object
        .entry("stop_on_status_codes".to_string())
        .or_insert_with(|| serde_json::json!([]));
    let status_values = statuses
        .as_array_mut()
        .expect("provider stop_on_status_codes test config should be an array");
    if !status_values
        .iter()
        .any(|value| value.as_u64() == Some(u64::from(status_code)))
    {
        status_values.push(serde_json::json!(status_code));
    }
    provider.config = Some(config);
    provider
}

/// Wait until the gateway has recorded the stream attempt as `expected`.
///
/// The app's own suite ran these scenarios on a current-thread runtime, so the
/// request candidate row was already terminal by the time the client observed
/// EOF. The integration suite runs on the multi-thread runtime the migration
/// standardizes on; the gateway finalizes the candidate just after the response
/// body ends, so the assertions poll for the same terminal row instead of
/// relying on scheduler ordering.
pub async fn wait_for_request_candidate_status(
    repository: &InMemoryRequestCandidateRepository,
    request_id: &str,
    expected: RequestCandidateStatus,
) -> Vec<StoredRequestCandidate> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let candidates = repository
            .list_by_request_id(request_id)
            .await
            .expect("request candidate trace should read");
        if candidates.len() == 1 && candidates[0].status == expected {
            return candidates;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "request candidate {request_id} did not reach {expected:?} within 5s; last state: {candidates:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Wait until a failover trace has recorded `minimum_records` attempts, at
/// least one of which succeeded.
pub async fn wait_for_request_candidate_success(
    repository: &InMemoryRequestCandidateRepository,
    request_id: &str,
    minimum_records: usize,
) -> Vec<StoredRequestCandidate> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let candidates = repository
            .list_by_request_id(request_id)
            .await
            .expect("request candidate trace should read");
        if candidates.len() >= minimum_records
            && candidates
                .iter()
                .any(|candidate| candidate.status == RequestCandidateStatus::Success)
        {
            return candidates;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "request candidate {request_id} did not reach a success within 5s; last state: {candidates:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
