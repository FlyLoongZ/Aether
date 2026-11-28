use crate::control::GatewayPublicRequestContext;
use crate::test_support::{seal_auth_api_key, seal_catalog_api_key};
use aether_data_contracts::repository::{
    candidates::{RequestCandidateStatus, StoredRequestCandidate},
    provider_catalog::{
        StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
    },
    usage::StoredRequestUsageAudit,
};
use axum::http::{self, Uri};
use chrono::{DateTime, Utc};
use serde_json::json;

use aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord;
use aether_data_contracts::repository::users::{StoredUserAuthRecord, StoredUserExportRow};

/// These fixtures spell request-candidate start/created instants in epoch seconds.
fn ts(secs: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(secs, 0).expect("test instant should be representable")
}

pub(super) fn request_context(method: http::Method, uri: &str) -> GatewayPublicRequestContext {
    GatewayPublicRequestContext::from_request_parts(
        "trace-123",
        &method,
        &uri.parse::<Uri>().expect("uri should parse"),
        &http::HeaderMap::new(),
        None,
    )
}

pub(super) fn sample_usage(
    request_id: &str,
    provider_id: &str,
    provider_name: &str,
    total_tokens: i32,
    total_cost_usd: f64,
    status: &str,
    status_code: Option<i32>,
    created_at: i64,
) -> StoredRequestUsageAudit {
    let is_error = status_code.is_some_and(|value| value >= 400)
        || status.trim().eq_ignore_ascii_case("failed")
        || status.trim().eq_ignore_ascii_case("error");
    StoredRequestUsageAudit::new(
        format!("usage-{request_id}"),
        request_id.to_string(),
        Some("user-1".to_string()),
        Some("api-key-1".to_string()),
        Some("alice".to_string()),
        Some("monitoring-key".to_string()),
        provider_name.to_string(),
        "gpt-4.1".to_string(),
        None,
        Some(provider_id.to_string()),
        Some("endpoint-1".to_string()),
        Some("provider-key-1".to_string()),
        Some("chat".to_string()),
        Some("openai:chat".to_string()),
        Some("openai".to_string()),
        Some("chat".to_string()),
        Some("openai:chat".to_string()),
        Some("openai".to_string()),
        Some("chat".to_string()),
        false,
        false,
        total_tokens / 2,
        total_tokens / 2,
        total_tokens,
        total_cost_usd,
        total_cost_usd,
        status_code,
        is_error.then(|| "boom".to_string()),
        is_error.then(|| "upstream_error".to_string()),
        Some(120),
        Some(30),
        status.to_string(),
        "billed".to_string(),
        ts(created_at),
        ts(created_at),
        Some(ts(created_at)),
    )
    .expect("usage should build")
}

pub(super) fn sample_candidate(
    id: &str,
    request_id: &str,
    candidate_index: i32,
    status: RequestCandidateStatus,
    started_at_secs: Option<i64>,
    latency_ms: Option<i32>,
    status_code: Option<i32>,
) -> StoredRequestCandidate {
    StoredRequestCandidate::new(
        id.to_string(),
        request_id.to_string(),
        Some("user-1".to_string()),
        Some("api-key-1".to_string()),
        Some("alice".to_string()),
        Some("default".to_string()),
        candidate_index,
        0,
        Some("provider-1".to_string()),
        Some("endpoint-1".to_string()),
        Some("provider-key-1".to_string()),
        status,
        None,
        false,
        status_code,
        None,
        None,
        latency_ms,
        Some(1),
        None,
        Some(json!({"cache_1h": true})),
        ts(100 + i64::from(candidate_index)),
        started_at_secs.map(ts),
        started_at_secs.map(|secs| ts(secs + 1)),
    )
    .expect("candidate should build")
}

pub(super) fn sample_provider() -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        "provider-1".to_string(),
        "OpenAI".to_string(),
        Some("https://openai.com".to_string()),
        "custom".to_string(),
    )
    .expect("provider should build")
}

pub(super) fn sample_endpoint() -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        "endpoint-1".to_string(),
        "provider-1".to_string(),
        "openai:chat".to_string(),
        Some("openai".to_string()),
        Some("chat".to_string()),
        true,
    )
    .expect("endpoint should build")
}

pub(super) fn sample_key() -> StoredProviderCatalogKey {
    StoredProviderCatalogKey::new(
        "provider-key-1".to_string(),
        "provider-1".to_string(),
        "prod-key".to_string(),
        "api_key".to_string(),
        Some(json!({"cache_1h": true})),
        true,
    )
    .expect("key should build")
}

pub(super) fn sample_monitoring_auth_user(user_id: &str) -> StoredUserAuthRecord {
    StoredUserAuthRecord::new(
        user_id.to_string(),
        Some("alice@example.com".to_string()),
        true,
        "alice".to_string(),
        None,
        "user".to_string(),
        "local".to_string(),
        true,
        false,
        None,
        None,
    )
    .expect("auth user should build")
}

pub(super) fn sample_monitoring_export_user(user_id: &str) -> StoredUserExportRow {
    StoredUserExportRow::new(
        user_id.to_string(),
        Some("alice@example.com".to_string()),
        true,
        "alice".to_string(),
        None,
        "user".to_string(),
        "local".to_string(),
        None,
        true,
    )
    .expect("export user should build")
}

pub(super) fn sample_monitoring_export_api_key(
    user_id: &str,
    api_key_id: &str,
) -> StoredAuthApiKeyExportRecord {
    StoredAuthApiKeyExportRecord::new(
        user_id.to_string(),
        api_key_id.to_string(),
        format!("hash-{api_key_id}"),
        // The monitoring export never opens the stored value; it only needs a
        // current-format envelope bound to this API-key record.
        Some(seal_auth_api_key(
            user_id,
            api_key_id,
            false,
            "sk-user-monitoring-1234",
        )),
        Some("Alice Key".to_string()),
        None,
        None,
        None,
        None,
        None,
        None,
        true,
        None,
        false,
        0,
        0,
        0.0,
        false,
    )
    .expect("export api key should build")
}

pub(super) fn sample_monitoring_catalog_endpoint() -> StoredProviderCatalogEndpoint {
    sample_endpoint()
        .with_transport_fields(
            "https://api.openai.example/v1".to_string(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("endpoint transport fields should build")
}

pub(super) fn sample_monitoring_catalog_key() -> StoredProviderCatalogKey {
    sample_key()
        .with_transport_fields(
            None,
            seal_catalog_api_key(
                "provider-1",
                "provider-key-1",
                "sk-upstream-monitoring-5678",
            ),
            None,
            Some(json!({"cache": 1.0})),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("provider key transport fields should build")
}
