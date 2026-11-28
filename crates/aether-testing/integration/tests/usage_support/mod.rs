//! Fixtures shared by the usage integration scenarios.
//!
//! These were copied out of the gateway's private `#[cfg(test)]` module so the
//! scenarios can run against the public `testkit` surface. App-independent
//! fixtures come from `aether_gateway_fixtures`; only the helpers that need the
//! admin HTTP surface (credential seeding and detail loading) stay here.

#![allow(dead_code)] // every integration target links only part of this module

use std::sync::Arc;
use std::time::Duration;

use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::candidate_selection::{
    StoredMinimalCandidateSelectionRow, StoredProviderModelMapping,
};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::usage::{StoredRequestUsageAudit, UsageReadRepository};
use aether_data_memory::users::InMemoryUserReadRepository;
use aether_gateway_fixtures::{
    local_openai_auth_snapshot, local_openai_candidate_row, local_openai_endpoint,
    local_openai_key, local_openai_provider, sample_auth_snapshot_with, seal_catalog_api_key,
    test_admin_session_record, test_admin_user_record, LocalOpenAiSpec, TEST_ADMIN_DEVICE_ID,
    TEST_ADMIN_SESSION_ID,
};
use axum::http::StatusCode;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub fn hash_api_key(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

const LOCAL_OPENAI_SPEC: LocalOpenAiSpec<'static> = LocalOpenAiSpec {
    id_suffix: "openai-usage-local-1",
    provider_name: "openai",
    provider_priority: 1,
    secret: "sk-upstream-openai",
};

pub fn sample_local_openai_auth_snapshot(
    api_key_id: &str,
    user_id: &str,
) -> StoredAuthApiKeySnapshot {
    local_openai_auth_snapshot(api_key_id, user_id)
}

pub fn sample_local_openai_candidate_row() -> StoredMinimalCandidateSelectionRow {
    local_openai_candidate_row(&LOCAL_OPENAI_SPEC)
}

pub fn sample_local_openai_provider() -> StoredProviderCatalogProvider {
    local_openai_provider(&LOCAL_OPENAI_SPEC)
}

pub fn sample_local_openai_key() -> StoredProviderCatalogKey {
    local_openai_key(&LOCAL_OPENAI_SPEC)
}

pub fn sample_local_openai_endpoint() -> StoredProviderCatalogEndpoint {
    local_openai_endpoint(&LOCAL_OPENAI_SPEC, "https://api.openai.example/v1")
}

/// Auth snapshot for the claude-cli local-miss scenarios: the client speaks the
/// claude messages format while the only candidate is an `openai:responses` CLI.
pub fn claude_cli_auth_snapshot(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        json!(["claude", "RightCode"]),
        json!(["claude:messages"]),
        json!(["gpt-5.4"]),
    )
}

pub fn claude_cli_candidate_row(suffix: &str) -> StoredMinimalCandidateSelectionRow {
    let id = |prefix: &str| format!("{prefix}-claude-cli-{suffix}");
    StoredMinimalCandidateSelectionRow {
        provider_id: id("provider"),
        provider_name: "RightCode".to_string(),
        provider_type: "custom".to_string(),
        provider_priority: 10,
        provider_is_active: true,
        endpoint_id: id("endpoint"),
        endpoint_api_format: "openai:responses".to_string(),
        endpoint_api_family: Some("openai".to_string()),
        endpoint_kind: Some("cli".to_string()),
        endpoint_is_active: true,
        key_id: id("key"),
        key_name: "codex".to_string(),
        key_auth_type: "bearer".to_string(),
        key_is_active: true,
        key_api_formats: Some(vec!["openai:responses".to_string()]),
        key_allowed_models: None,
        key_capabilities: None,
        key_internal_priority: 5,
        key_global_priority_by_format: Some(json!({"openai:responses": 1})),
        model_id: id("model"),
        global_model_id: id("global-model"),
        global_model_name: "gpt-5.4".to_string(),
        global_model_mappings: None,
        global_model_supports_streaming: Some(true),
        model_provider_model_name: "gpt-5.4".to_string(),
        model_provider_model_mappings: Some(vec![StoredProviderModelMapping {
            name: "gpt-5.4".to_string(),
            priority: 1,
            api_formats: Some(vec!["openai:responses".to_string()]),
            endpoint_ids: None,
            operations: None,
        }]),
        model_supports_streaming: Some(true),
        model_is_active: true,
        model_is_available: true,
    }
}

pub fn claude_cli_provider(suffix: &str) -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        format!("provider-claude-cli-{suffix}"),
        "RightCode".to_string(),
        Some("https://right.codes".to_string()),
        "custom".to_string(),
    )
    .expect("provider should build")
    .with_transport_fields(
        true,
        false,
        false,
        None,
        Some(1),
        None,
        Some(20.0),
        None,
        None,
    )
}

pub fn claude_cli_endpoint(suffix: &str) -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        format!("endpoint-claude-cli-{suffix}"),
        format!("provider-claude-cli-{suffix}"),
        "openai:responses".to_string(),
        Some("openai".to_string()),
        Some("cli".to_string()),
        true,
    )
    .expect("endpoint should build")
    .with_transport_fields(
        "https://right.codes/codex".to_string(),
        None,
        None,
        Some(1),
        Some("/v1/messages".to_string()),
        None,
        None,
        None,
    )
    .expect("endpoint transport should build")
}

pub fn claude_cli_key(suffix: &str, upstream_secret: &str) -> StoredProviderCatalogKey {
    let provider_id = format!("provider-claude-cli-{suffix}");
    let key_id = format!("key-claude-cli-{suffix}");
    StoredProviderCatalogKey::new(
        key_id.clone(),
        provider_id.clone(),
        "codex".to_string(),
        "bearer".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(json!(["openai:responses"])),
        seal_catalog_api_key(&provider_id, &key_id, upstream_secret),
        None,
        None,
        Some(json!({"openai:responses": 1})),
        None,
        None,
        None,
        None,
    )
    .expect("key transport should build")
}

/// Deeply nested JSON used to exercise captured-body depth limits.
pub fn deep_nested_metadata(levels: usize) -> Value {
    let mut current = json!({"leaf": "value"});
    for depth in 0..levels {
        current = json!({
            "depth": depth,
            "child": current
        });
    }
    current
}

/// Usage terminal events are written on a shared background runtime; under
/// full-suite parallel load they can lag noticeably behind the request/response
/// assertion path. Polling keeps the assertion on the terminal status instead.
pub async fn wait_for_usage_status<T>(
    repository: &T,
    request_id: &str,
    expected_status: &str,
) -> StoredRequestUsageAudit
where
    T: UsageReadRepository + ?Sized,
{
    wait_for_usage_status_with_timeout(
        repository,
        request_id,
        expected_status,
        Duration::from_secs(60),
    )
    .await
}

pub async fn wait_for_usage_status_with_timeout<T>(
    repository: &T,
    request_id: &str,
    expected_status: &str,
    timeout: Duration,
) -> StoredRequestUsageAudit
where
    T: UsageReadRepository + ?Sized,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let stored = repository
            .find_by_request_id(request_id)
            .await
            .expect("usage lookup should succeed");
        if stored
            .as_ref()
            .is_some_and(|usage| usage.status == expected_status)
        {
            return stored.expect("usage should be present once the expected status is observed");
        }
        if tokio::time::Instant::now() >= deadline {
            let observed = stored
                .as_ref()
                .map(|usage| usage.status.as_str())
                .unwrap_or("<missing>");
            panic!(
                "usage should reach status {expected_status} within {:?}, last observed status: {observed}",
                timeout
            );
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

pub fn strip_sse_keepalive_comments(body: &str) -> String {
    body.replace(": aether-keepalive\n\n", "")
}

/// Fixed administrator identity seeded into the data state by the admin-detail
/// scenarios, so the admin HTTP surface resolves the same token fixtures the
/// app's unit tests use.
pub fn admin_user_repository() -> Arc<InMemoryUserReadRepository> {
    Arc::new(
        InMemoryUserReadRepository::seed_auth_users([test_admin_user_record()]).with_user_sessions(
            [test_admin_session_record(
                TEST_ADMIN_SESSION_ID,
                TEST_ADMIN_DEVICE_ID,
            )],
        ),
    )
}

/// The gateway binary reads the JWT secret from the environment and rejects the
/// compiled-in test secret outside `cfg(test)`. Integration scenarios set a
/// dedicated non-default secret once, before any fixture token is minted.
fn ensure_test_jwt_secret() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if std::env::var("JWT_SECRET_KEY").is_err() {
            std::env::set_var(
                "JWT_SECRET_KEY",
                "aether-integration-usage-jwt-secret-32-bytes-min",
            );
        }
    });
}

pub fn admin_access_token() -> &'static str {
    ensure_test_jwt_secret();
    aether_gateway_fixtures::test_admin_access_token()
}

/// Load the admin usage detail contract over HTTP, replacing the app-internal
/// helper that called the local admin handler directly.
///
/// The app-internal helper also asserted the response carried an
/// `AdminAuditEvent` extension. HTTP responses do not expose extensions, and
/// admin audit attachment is covered by the control/admin scenarios, so this
/// checks the status and payload only.
pub async fn load_admin_usage_capture_detail(
    gateway_url: &str,
    usage_id: &str,
    include_bodies: bool,
) -> Value {
    ensure_test_jwt_secret();
    let response = reqwest::Client::new()
        .get(format!(
            "{gateway_url}/api/admin/usage/{usage_id}?include_bodies={include_bodies}"
        ))
        .bearer_auth(admin_access_token())
        .header("x-client-device-id", TEST_ADMIN_DEVICE_ID)
        .send()
        .await
        .expect("admin usage detail request should succeed");
    assert_eq!(response.status(), StatusCode::OK);
    response
        .json()
        .await
        .expect("admin usage detail body should parse")
}
