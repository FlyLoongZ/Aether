//! Canonical implementations shared by duplicated per-scenario fixtures.

#![allow(dead_code, unused_imports)]

use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_gateway_fixtures::*;
use serde_json::json;

pub fn fixture_8076a26f(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    crate::support::ai_execute_support::sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["openai", "gemini"]),
        serde_json::json!(["openai:chat"]),
        serde_json::json!(["gpt-5"]),
    )
}

pub fn fixture_3e285d87(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    crate::support::ai_execute_support::sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["openai", "claude"]),
        serde_json::json!(["openai:chat"]),
        serde_json::json!(["gpt-5"]),
    )
}

pub fn fixture_8a4c8e1b(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    crate::support::ai_execute_support::sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["openai", "gemini"]),
        serde_json::json!(["openai:responses"]),
        serde_json::json!(["gpt-5"]),
    )
}

pub fn fixture_49364e01(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    crate::support::ai_execute_support::sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["claude"]),
        serde_json::json!(["claude:messages"]),
        serde_json::json!(["claude-sonnet-4"]),
    )
}

pub fn fixture_95562ae6(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    crate::support::ai_execute_support::sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["claude"]),
        serde_json::json!(["claude:messages"]),
        serde_json::json!(["claude-model"]),
    )
}

pub fn fixture_40f249ed(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    crate::support::ai_execute_support::sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["gemini"]),
        serde_json::json!(["gemini:generate_content"]),
        serde_json::json!(["gemini-2.5-pro"]),
    )
}

pub fn fixture_835f3a51(
    key_id: &str,
    provider_id: &str,
    secret: &str,
    global_priority: i32,
) -> StoredProviderCatalogKey {
    StoredProviderCatalogKey::new(
        key_id.to_string(),
        provider_id.to_string(),
        "prod".to_string(),
        "api_key".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(serde_json::json!(["openai:chat"])),
        seal_catalog_api_key(provider_id, key_id, secret),
        None,
        None,
        Some(serde_json::json!({"openai:chat": global_priority})),
        None,
        None,
        None,
        None,
    )
    .expect("key transport should build")
}

pub fn fixture_a3f46d5c() -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        "provider-codex-image-stream-local-1".to_string(),
        "codex".to_string(),
        Some("https://chatgpt.com".to_string()),
        "codex".to_string(),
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

pub fn fixture_2e2dd032() -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        "endpoint-codex-image-stream-local-1".to_string(),
        "provider-codex-image-stream-local-1".to_string(),
        "openai:image".to_string(),
        Some("openai".to_string()),
        Some("image".to_string()),
        true,
    )
    .expect("endpoint should build")
    .with_transport_fields(
        "https://chatgpt.com/backend-api/codex".to_string(),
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

pub fn fixture_d488ffd6() -> StoredProviderCatalogKey {
    let encrypted_auth_config = seal_catalog_auth_config(
        "provider-codex-image-stream-local-1",
        "key-codex-image-stream-local-1",
        r#"{"provider_type":"codex","refresh_token":"rt-codex-image-stream-local-123"}"#,
    );
    StoredProviderCatalogKey::new(
        "key-codex-image-stream-local-1".to_string(),
        "provider-codex-image-stream-local-1".to_string(),
        "oauth".to_string(),
        "oauth".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(serde_json::json!(["openai:image"])),
        seal_catalog_api_key(
            "provider-codex-image-stream-local-1",
            "key-codex-image-stream-local-1",
            "__placeholder__",
        ),
        Some(encrypted_auth_config),
        None,
        Some(serde_json::json!({"openai:image": 1})),
        None,
        None,
        None,
        None,
    )
    .expect("key transport should build")
}

pub fn fixture_5b90dc42(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    crate::support::ai_execute_support::sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["openai", "codex"]),
        serde_json::json!(["openai:image"]),
        serde_json::json!(["gpt-image-2"]),
    )
}

pub fn fixture_067decf0() -> StoredMinimalCandidateSelectionRow {
    crate::support::ai_execute_support::minimal_candidate_row(
        &crate::support::ai_execute_support::CandidateRowSpec {
            id_suffix: "codex-image-stream-local-1",
            provider_name: "codex",
            provider_type: "codex",
            api_format: "openai:image",
            api_family: "openai",
            endpoint_kind: Some("image"),
            key_name: "oauth",
            key_auth_type: "oauth",
            global_model_name: "gpt-image-2",
            upstream_model: "gpt-image-2",
        },
    )
}

pub fn fixture_80be0feb() -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        "provider-claude-cli-local-1".to_string(),
        "claude".to_string(),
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
        Some(serde_json::json!({"url":"http://provider-proxy.internal:8080"})),
        Some(20.0),
        None,
        None,
    )
}

pub fn fixture_8567e266() -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        "endpoint-claude-cli-local-1".to_string(),
        "provider-claude-cli-local-1".to_string(),
        "claude:messages".to_string(),
        Some("claude".to_string()),
        Some("cli".to_string()),
        true,
    )
    .expect("endpoint should build")
    .with_transport_fields(
        "https://api.anthropic.example".to_string(),
        Some(serde_json::json!([
            {"action":"set","key":"x-endpoint-tag","value":"claude-cli-local"}
        ])),
        Some(serde_json::json!([
            {"action":"set","path":"metadata.mode","value":"safe"},
            {"action":"rename","from":"metadata.client","to":"metadata.source"}
        ])),
        Some(2),
        Some("/custom/v1/messages".to_string()),
        None,
        None,
        None,
    )
    .expect("endpoint transport should build")
}

pub fn fixture_015d7658() -> StoredProviderCatalogKey {
    StoredProviderCatalogKey::new(
        "key-claude-cli-local-1".to_string(),
        "provider-claude-cli-local-1".to_string(),
        "prod".to_string(),
        "bearer".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(serde_json::json!(["claude:messages"])),
        seal_catalog_api_key(
            "provider-claude-cli-local-1",
            "key-claude-cli-local-1",
            "sk-upstream-claude-cli",
        ),
        None,
        None,
        Some(serde_json::json!({"claude:messages": 1})),
        None,
        None,
        Some(serde_json::json!({"enabled": true, "node_id":"proxy-node-claude-cli-local"})),
        Some(serde_json::json!({"transport_profile":"chrome_136"})),
    )
    .expect("key transport should build")
}

pub fn fixture_a8d696ff() -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        "provider-claude-local-1".to_string(),
        "claude".to_string(),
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
        Some(serde_json::json!({"url":"http://provider-proxy.internal:8080"})),
        Some(20.0),
        None,
        None,
    )
}

pub fn fixture_3f2ea376() -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        "endpoint-claude-local-1".to_string(),
        "provider-claude-local-1".to_string(),
        "claude:messages".to_string(),
        Some("claude".to_string()),
        Some("chat".to_string()),
        true,
    )
    .expect("endpoint should build")
    .with_transport_fields(
        "https://api.anthropic.example".to_string(),
        Some(serde_json::json!([
            {"action":"set","key":"x-endpoint-tag","value":"claude-chat-local"}
        ])),
        Some(serde_json::json!([
            {"action":"set","path":"metadata.mode","value":"safe"},
            {"action":"rename","from":"metadata.client","to":"metadata.source"}
        ])),
        Some(2),
        Some("/custom/v1/messages".to_string()),
        None,
        None,
        None,
    )
    .expect("endpoint transport should build")
}

pub fn fixture_40977126() -> StoredProviderCatalogKey {
    StoredProviderCatalogKey::new(
        "key-claude-local-1".to_string(),
        "provider-claude-local-1".to_string(),
        "prod".to_string(),
        "api_key".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(serde_json::json!(["claude:messages"])),
        seal_catalog_api_key(
            "provider-claude-local-1",
            "key-claude-local-1",
            "sk-upstream-claude-chat",
        ),
        None,
        None,
        Some(serde_json::json!({"claude:messages": 1})),
        None,
        None,
        Some(serde_json::json!({"enabled": true, "node_id":"proxy-node-claude-chat-local"})),
        Some(serde_json::json!({"transport_profile":"chrome_136"})),
    )
    .expect("key transport should build")
}

pub fn fixture_aa05bf39() -> StoredMinimalCandidateSelectionRow {
    minimal_candidate_row(&CandidateRowSpec {
        id_suffix: "claude-local-1",
        provider_name: "claude",
        provider_type: "custom",
        api_format: "claude:messages",
        api_family: "claude",
        endpoint_kind: Some("chat"),
        key_name: "prod",
        key_auth_type: "api_key",
        global_model_name: "claude-sonnet-4-5",
        upstream_model: "claude-sonnet-4-5-upstream",
    })
}

pub fn fixture_2f8f8527(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["claude"]),
        serde_json::json!(["claude:messages"]),
        serde_json::json!(["claude-model"]),
    )
}

pub fn fixture_bbb83bf5() -> StoredMinimalCandidateSelectionRow {
    minimal_candidate_row(&CandidateRowSpec {
        id_suffix: "claude-cli-local-1",
        provider_name: "claude",
        provider_type: "custom",
        api_format: "claude:messages",
        api_family: "claude",
        endpoint_kind: Some("cli"),
        key_name: "prod",
        key_auth_type: "bearer",
        global_model_name: "claude-model",
        upstream_model: "claude-upstream-model",
    })
}

pub fn fixture_1f7ad188(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["openai"]),
        serde_json::json!(["openai:responses"]),
        serde_json::json!(["gpt-5"]),
    )
}

pub fn fixture_d8d1f1b9(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["openai", "claude"]),
        serde_json::json!(["openai:responses"]),
        serde_json::json!(["gpt-5"]),
    )
}

pub fn fixture_fdcd0cb8() -> StoredProviderCatalogProvider {
    StoredProviderCatalogProvider::new(
        "provider-gemini-local-1".to_string(),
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
        Some(serde_json::json!({"url":"http://provider-proxy.internal:8080"})),
        Some(20.0),
        None,
        None,
    )
}

pub fn fixture_1c569aeb() -> StoredProviderCatalogEndpoint {
    StoredProviderCatalogEndpoint::new(
        "endpoint-gemini-local-1".to_string(),
        "provider-gemini-local-1".to_string(),
        "gemini:generate_content".to_string(),
        Some("gemini".to_string()),
        Some("chat".to_string()),
        true,
    )
    .expect("endpoint should build")
    .with_transport_fields(
        "https://generativelanguage.googleapis.com".to_string(),
        Some(serde_json::json!([
            {"action":"set","key":"x-endpoint-tag","value":"gemini-chat-local"}
        ])),
        Some(serde_json::json!([
            {"action":"set","path":"metadata.mode","value":"safe"},
            {"action":"rename","from":"metadata.client","to":"metadata.source"},
            {"action":"drop","path":"toolConfig"}
        ])),
        Some(2),
        Some("/custom/v1beta/models/gemini-2.5-pro-upstream:generateContent".to_string()),
        None,
        None,
        None,
    )
    .expect("endpoint transport should build")
}

pub fn fixture_02187315() -> StoredProviderCatalogKey {
    StoredProviderCatalogKey::new(
        "key-gemini-local-1".to_string(),
        "provider-gemini-local-1".to_string(),
        "prod".to_string(),
        "api_key".to_string(),
        None,
        true,
    )
    .expect("key should build")
    .with_transport_fields(
        Some(serde_json::json!(["gemini:generate_content"])),
        seal_catalog_api_key(
            "provider-gemini-local-1",
            "key-gemini-local-1",
            "sk-upstream-gemini-chat",
        ),
        None,
        None,
        Some(serde_json::json!({"gemini:generate_content": 1})),
        None,
        None,
        Some(serde_json::json!({"enabled": true, "node_id":"proxy-node-gemini-chat-local"})),
        Some(serde_json::json!({"transport_profile":"chrome_136"})),
    )
    .expect("key transport should build")
}

pub fn fixture_5a6d544e(api_key_id: &str, user_id: &str) -> StoredAuthApiKeySnapshot {
    sample_auth_snapshot_with(
        api_key_id,
        user_id,
        "alice",
        "alice@example.com",
        serde_json::json!(["gemini"]),
        serde_json::json!(["gemini:generate_content"]),
        serde_json::json!(["gemini-2.5-pro"]),
    )
}

pub fn fixture_af0db671() -> StoredMinimalCandidateSelectionRow {
    minimal_candidate_row(&CandidateRowSpec {
        id_suffix: "gemini-local-1",
        provider_name: "gemini",
        provider_type: "custom",
        api_format: "gemini:generate_content",
        api_family: "gemini",
        endpoint_kind: Some("chat"),
        key_name: "prod",
        key_auth_type: "api_key",
        global_model_name: "gemini-2.5-pro",
        upstream_model: "gemini-2.5-pro-upstream",
    })
}
