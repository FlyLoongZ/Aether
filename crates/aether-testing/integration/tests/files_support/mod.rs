//! Fixtures shared by the Gemini Files integration scenarios.
//!
//! These were copied out of the gateway's private `#[cfg(test)]` module so the
//! scenarios can run against the public `testkit` surface. The only behavioural
//! change is credential sealing, which now goes through
//! `aether_gateway_fixtures` instead of a private `AppState` helper.

#![allow(dead_code)] // every integration target links only part of this module

use std::sync::Arc;

use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::candidate_selection::{
    StoredMinimalCandidateSelectionRow, StoredProviderModelMapping,
};
use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus, StoredRequestCandidate,
};
use aether_data_contracts::repository::gemini_file_mappings::StoredGeminiFileMapping;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::proxy_nodes::StoredProxyNode;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::proxy_nodes::InMemoryProxyNodeRepository;
use aether_gateway_fixtures::{sample_auth_snapshot_with, seal_catalog_api_key, ts};
use serde_json::json;
use sha2::{Digest, Sha256};

pub fn hash_api_key(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn sample_files_auth_snapshot(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        json!(["gemini"]),
        json!(["gemini:files"]),
        json!(["gemini-2.5-pro"]),
    )
}

pub fn sample_files_candidate_row() -> StoredMinimalCandidateSelectionRow {
    StoredMinimalCandidateSelectionRow {
        provider_id: "provider-gemini-files-local-1".to_string(),
        provider_name: "gemini".to_string(),
        provider_type: "custom".to_string(),
        provider_priority: 10,
        provider_is_active: true,
        endpoint_id: "endpoint-gemini-files-local-1".to_string(),
        endpoint_api_format: "gemini:files".to_string(),
        endpoint_api_family: Some("gemini".to_string()),
        endpoint_kind: Some("files".to_string()),
        endpoint_is_active: true,
        key_id: "key-gemini-files-local-1".to_string(),
        key_name: "prod".to_string(),
        key_auth_type: "api_key".to_string(),
        key_is_active: true,
        key_api_formats: Some(vec!["gemini:files".to_string()]),
        key_allowed_models: None,
        key_capabilities: Some(json!({"gemini_files": true})),
        key_internal_priority: 5,
        key_global_priority_by_format: Some(json!({"gemini:files": 1})),
        model_id: "model-gemini-files-local-1".to_string(),
        global_model_id: "global-model-gemini-files-local-1".to_string(),
        global_model_name: "gemini-2.5-pro".to_string(),
        global_model_mappings: None,
        global_model_supports_streaming: Some(true),
        model_provider_model_name: "gemini-2.5-pro-upstream".to_string(),
        model_provider_model_mappings: Some(vec![StoredProviderModelMapping {
            name: "gemini-2.5-pro-upstream".to_string(),
            priority: 1,
            api_formats: Some(vec!["gemini:files".to_string()]),
            endpoint_ids: None,
            operations: None,
        }]),
        model_supports_streaming: Some(true),
        model_is_active: true,
        model_is_available: true,
    }
}

pub fn sample_files_provider_catalog_provider() -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        "provider-gemini-files-local-1".to_string(),
        "gemini".to_string(),
        Some("https://example.com".to_string()),
        "custom".to_string(),
    )
    .expect("provider should build")
    .with_transport_fields(
        true,
        false,
        false,
        None,
        Some(2),
        None,
        Some(20.0),
        None,
        None,
    )
}

pub fn sample_files_provider_catalog_endpoint() -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        "endpoint-gemini-files-local-1".to_string(),
        "provider-gemini-files-local-1".to_string(),
        "gemini:files".to_string(),
        Some("gemini".to_string()),
        Some("files".to_string()),
        true,
    )
    .expect("endpoint should build")
    .with_transport_fields(
        "https://generativelanguage.googleapis.com".to_string(),
        None,
        None,
        Some(2),
        None,
        None,
        None,
        None,
    )
    .expect("endpoint transport should build")
}

pub fn sample_files_provider_catalog_key() -> StoredProviderCatalogKey {
    StoredProviderCatalogKey::new(
        "key-gemini-files-local-1".to_string(),
        "provider-gemini-files-local-1".to_string(),
        "prod".to_string(),
        "api_key".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(json!(["gemini:files"])),
        seal_catalog_api_key(
            "provider-gemini-files-local-1",
            "key-gemini-files-local-1",
            "sk-upstream-gemini-files",
        ),
        None,
        Some(json!({"gemini_files": true})),
        Some(json!({"gemini:files": 1})),
        None,
        None,
        None,
        None,
    )
    .expect("key transport should build")
}

pub fn sample_files_proxy_node_repository<I, S>(node_ids: I) -> Arc<InMemoryProxyNodeRepository>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let nodes = node_ids.into_iter().map(|node_id| {
        let node_id = node_id.as_ref();
        StoredProxyNode::new(
            node_id.to_string(),
            format!("files-test-{node_id}"),
            "127.0.0.1".to_string(),
            1,
            "online".to_string(),
        )
        .expect("files test proxy node should build")
        .with_manual_proxy_fields(Some("http://127.0.0.1:1".to_string()), None, None)
        .with_node_generation(format!("files-test-generation-{node_id}"))
    });
    Arc::new(InMemoryProxyNodeRepository::seed(nodes))
}

pub fn sample_owned_file_mapping(file_name: &str, user_id: &str) -> StoredGeminiFileMapping {
    let mut mapping = StoredGeminiFileMapping::new(
        format!("mapping-{user_id}-{file_name}"),
        file_name.to_string(),
        "key-gemini-files-local-1".to_string(),
        ts(1_700_000_000_000),
        ts(4_102_444_800),
    )
    .expect("file mapping should build");
    mapping.user_id = Some(user_id.to_string());
    mapping
}

/// Wait for a request candidate trace to reach `expected`.
///
/// The streaming finalizer records the terminal candidate status in the same
/// background task that writes usage, so it can land just after the client
/// response body ends. Polling keeps the assertion on the terminal status
/// instead of weakening it to whatever was stored first.
pub async fn wait_for_request_candidate_status(
    repository: &InMemoryRequestCandidateRepository,
    request_id: &str,
    expected: RequestCandidateStatus,
) -> Vec<StoredRequestCandidate> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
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
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}
