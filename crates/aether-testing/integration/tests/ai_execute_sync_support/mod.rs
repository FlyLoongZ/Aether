//! Fixtures shared by the migrated `ai_execute` sync integration scenarios.
//!
//! The gateway's own sync suites kept these helpers in the private
//! `#[cfg(test)]` modules (`tests/support.rs` and `tests/ai_execute/mod.rs`).
//! This copy only uses the public `testkit` surface: `build_router_with_state`,
//! `AppState`'s `*_for_testkit` builders, the in-memory repositories and the
//! app-independent `aether_gateway_fixtures` fixtures. Execution is scripted
//! through the public testkit closures; no `/v1/execute` HTTP mock remains.
//!
//! Scenarios import the whole module (`use ai_execute_sync_support::*;`) so a
//! migrated test body keeps the helper names it had inside the gateway crate
//! while every execution target links only one copy of each fixture.

#![allow(dead_code)] // every integration target links only part of this module
#![allow(unused_imports)] // the prelude re-exports the union of all sync fixtures

pub use aether_contracts::headers::{
    EXECUTION_PATH_HEADER, LOCAL_EXECUTION_RUNTIME_MISS_REASON_HEADER, TRACE_ID_HEADER,
};
pub use aether_data_contracts::repository::auth::{
    StoredAuthApiKeyExportRecord, StoredAuthApiKeySnapshot,
};
pub use aether_data_contracts::repository::candidate_selection::{
    StoredMinimalCandidateSelectionRow, StoredProviderModelMapping,
};
pub use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus, RequestCandidateWriteRepository,
    UpsertRequestCandidateRecord,
};
pub use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
pub use aether_data_contracts::repository::proxy_nodes::StoredProxyNode;
pub use aether_data_contracts::repository::usage::{StoredRequestUsageAudit, UsageReadRepository};
pub use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
pub use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
pub use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
pub use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
pub use aether_data_memory::proxy_nodes::InMemoryProxyNodeRepository;
pub use aether_data_memory::usage::InMemoryUsageReadRepository;
pub use aether_gateway::testkit::EXECUTION_PATH_LOCAL_EXECUTION_RUNTIME_MISS;
pub use aether_gateway::{build_router_with_state, AppState, UsageRuntimeConfig};
pub use aether_gateway_data::GatewayDataState;
pub use aether_gateway_fixtures::{
    encode_event_frame, encode_kiro_error_frame, encode_kiro_event_frame,
    encode_kiro_exception_frame, header_string, minimal_candidate_row, payload_string,
    provider_catalog_key, sample_auth_snapshot, sample_auth_snapshot_claude,
    sample_auth_snapshot_kiro, sample_auth_snapshot_openai_gemini, sample_auth_snapshot_with,
    seal_catalog_api_key, seal_catalog_auth_config, ts, CandidateRowSpec, CatalogKeySpec,
    DEV_ENCRYPTION_KEY,
};
pub use aether_testkit::SpawnedServer;
pub use axum::body::{to_bytes, Body};
pub use axum::extract::Request;
pub use axum::routing::any;
pub use axum::{Json, Router};
pub use http::StatusCode;
pub use serde_json::json;
pub use std::sync::{Arc, Mutex};

/// `x-aether-execution-path` value the sync execution runtime lane writes.
///
/// The app constant is private to the gateway crate; integration scenarios
/// assert the wire value the client observes.
pub const EXECUTION_PATH_EXECUTION_RUNTIME_SYNC: &str = "execution_runtime_sync";

/// System-config key that enables the model-directives feature.
///
/// The app constant lives in the gateway's private `system_features` module;
/// integration scenarios seed the same wire config key the admin surface writes.
pub const ENABLE_MODEL_DIRECTIVES_CONFIG_KEY: &str = "enable_model_directives";

/// Hex SHA-256 of an API key, as the API-key record stores it.
pub fn hash_api_key(value: &str) -> String {
    aether_gateway_fixtures::sha256_hex(value)
}

/// Spawn a router on a loopback port and return its base URL plus the handle
/// that keeps it alive. The handle aborts the server when it drops, which is
/// what the gateway crate's `start_server` join-handle `abort()` calls did.
pub async fn start_server(router: Router) -> (String, SpawnedServer) {
    let server = SpawnedServer::start(router)
        .await
        .expect("test server should start");
    (server.base_url().to_string(), server)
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

/// Build the real proxy-node repository used by execution-runtime fixtures.
///
/// Production proxy resolution deliberately fails closed when a configured
/// node id is missing or stale. These tests exercise the resolved-node path,
/// so each fixture must seed an online manual node just as deployment state
/// would. Manual nodes do not need a password when the configured URL has no
/// credentials.
pub fn ai_execute_proxy_node_repository<I, S>(node_ids: I) -> Arc<InMemoryProxyNodeRepository>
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
