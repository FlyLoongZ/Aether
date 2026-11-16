//! The orchestration tests that need a real `AppState`.
//!
//! Two groups stayed behind when the module moved to
//! [`aether_gateway_orchestration`], because both need the process's in-memory
//! catalog store (and, for the report path, the host's runtime KV) to answer:
//!
//! * the Codex quota breaker's account-scoped exclusion, which writes to the
//!   host's runtime state through `OrchestrationHost`;
//! * the Codex/Claude quota report effects, which read and CAS a catalog row
//!   through `OrchestrationHost` and log through the app's `short_request_id`.
//!
//! The pure projections and classifiers kept their tests in the crate, next to
//! the code. `effects/tests.rs` stayed in the app for the same reason as these
//! and lives beside this file.

use std::collections::BTreeMap;
use std::sync::Arc;

use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_gateway_orchestration::codex_quota_breaker::{
    codex_quota_breaker_blocks_candidate, install_codex_quota_exhaustion_breaker,
};
use aether_gateway_orchestration::report_effects::sync_codex_quota_from_response_headers;
use aether_usage_runtime::{GatewayStreamReportRequest, GatewaySyncReportRequest};
use serde_json::{json, Value};

use crate::data::GatewayDataState;
use aether_gateway_orchestration::report_effects::LocalReportEffect;
use crate::orchestration::{apply_local_report_effect, clear_local_report_effect_caches_for_tests};
use crate::AppState;

// ---------------------------------------------------------------------------
// Codex quota breaker (moved from `codex_quota_breaker.rs`)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn exhausted_account_immediately_blocks_a_different_catalog_key() {
    let state = AppState::new().expect("gateway state should build");
    let report_context = json!({
        "key_id": "key-first",
        "provider_request_headers": {
            "ChatGPT-Account-ID": "account-123"
        }
    });
    let quota_metadata = json!({
        "allowed": false,
        "limit_reached": true,
        "primary_used_percent": 100,
        "primary_reset_after_seconds": 60,
    });

    assert!(install_codex_quota_exhaustion_breaker(
        &state,
        Some(&report_context),
        &quota_metadata,
        "test",
    )
    .await
    .expect("breaker installation should succeed"));

    let same_account_other_key =
        BTreeMap::from([("chatgpt-account-id".to_string(), "account-123".to_string())]);
    assert!(codex_quota_breaker_blocks_candidate(
        &state,
        Some("codex"),
        Some("key-second"),
        &same_account_other_key,
    )
    .await
    .expect("breaker lookup should succeed"));

    let other_account =
        BTreeMap::from([("chatgpt-account-id".to_string(), "account-456".to_string())]);
    assert!(!codex_quota_breaker_blocks_candidate(
        &state,
        Some("codex"),
        Some("key-second"),
        &other_account,
    )
    .await
    .expect("breaker lookup should succeed"));
}

// ---------------------------------------------------------------------------
// Codex realtime quota reports (moved from `report_effects.rs`)
// ---------------------------------------------------------------------------

fn codex_headers(used_percent: f64, reset_at: u64) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("x-codex-plan-type".to_string(), "free".to_string()),
        (
            "x-codex-primary-used-percent".to_string(),
            used_percent.to_string(),
        ),
        ("x-codex-primary-reset-at".to_string(), reset_at.to_string()),
        (
            "x-codex-primary-window-minutes".to_string(),
            "300".to_string(),
        ),
    ])
}

fn codex_test_state(key_id: &str) -> AppState {
    let provider = StoredProviderCatalogProvider::new(
        "codex-provider".to_string(),
        "Codex".to_string(),
        None,
        "codex".to_string(),
    )
    .expect("provider should build");
    let key = StoredProviderCatalogKey::new(
        key_id.to_string(),
        provider.id.clone(),
        "Codex Key".to_string(),
        "oauth".to_string(),
        None,
        true,
    )
    .expect("key should build");
    let repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        vec![],
        vec![key],
    ));
    AppState::new()
        .expect("gateway state should build")
        .with_data_state_for_tests(
            GatewayDataState::with_provider_catalog_repository_for_tests(repository),
        )
}

async fn stored_codex_metadata(state: &AppState, key_id: &str) -> Value {
    state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await
        .expect("key should reload")
        .pop()
        .and_then(|key| key.upstream_metadata)
        .and_then(|metadata| metadata.get("codex").cloned())
        .expect("codex metadata should exist")
}

#[tokio::test]
async fn out_of_order_codex_quota_reports_keep_max_usage_and_allow_next_reset() {
    clear_local_report_effect_caches_for_tests();
    let key_id = "codex-out-of-order-quota-key";
    let state = codex_test_state(key_id);
    let report_context = json!({"key_id": key_id});
    let reset_at = 2_000_000_000u64;
    let higher = codex_headers(60.0, reset_at);
    let lower = codex_headers(50.0, reset_at);

    let (higher_result, lower_result) = tokio::join!(
        sync_codex_quota_from_response_headers(&state, Some(&report_context), &higher),
        sync_codex_quota_from_response_headers(&state, Some(&report_context), &lower),
    );
    higher_result.expect("higher quota report should complete");
    lower_result.expect("lower quota report should complete");

    let stored = stored_codex_metadata(&state, key_id).await;
    assert_eq!(stored["primary_used_percent"], json!(60.0));
    assert_eq!(stored["primary_reset_at"], json!(reset_at));

    let next_reset_at = reset_at + 18_000;
    assert!(sync_codex_quota_from_response_headers(
        &state,
        Some(&report_context),
        &codex_headers(2.0, next_reset_at),
    )
    .await
    .expect("new reset quota report should complete"));
    let reset = stored_codex_metadata(&state, key_id).await;
    assert_eq!(reset["primary_used_percent"], json!(2.0));
    assert_eq!(reset["primary_reset_at"], json!(next_reset_at));
}

#[tokio::test]
async fn non_success_sync_report_does_not_persist_codex_quota_headers() {
    let key_id = "codex-non-success-sync-report";
    let state = codex_test_state(key_id);
    let payload = GatewaySyncReportRequest {
        trace_id: "trace-non-success-sync".to_string(),
        report_kind: "openai_responses_sync_error".to_string(),
        report_context: Some(json!({"key_id": key_id})),
        status_code: 401,
        provider_headers: codex_headers(85.0, 2_000_000_000),
        client_headers: None,
        body_json: None,
        client_body_json: None,
        body_base64: None,
        telemetry: None,
    };

    apply_local_report_effect(&state, LocalReportEffect::Sync { payload: &payload }).await;

    let stored = state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await
        .expect("key should reload")
        .pop()
        .expect("key should exist");
    assert!(stored.upstream_metadata.is_none());
}

#[tokio::test]
async fn non_success_stream_report_does_not_persist_codex_quota_headers() {
    let key_id = "codex-non-success-stream-report";
    let state = codex_test_state(key_id);
    let payload = GatewayStreamReportRequest {
        trace_id: "trace-non-success-stream".to_string(),
        report_kind: "openai_responses_stream_error".to_string(),
        report_context: Some(json!({"key_id": key_id})),
        status_code: 429,
        provider_headers: codex_headers(95.0, 2_000_000_000),
        client_headers: None,
        provider_body_base64: None,
        provider_body_state: None,
        client_body_base64: None,
        client_body_state: None,
        terminal_summary: None,
        telemetry: None,
    };

    apply_local_report_effect(&state, LocalReportEffect::Stream { payload: &payload }).await;

    let stored = state
        .read_provider_catalog_keys_by_ids(&[key_id.to_string()])
        .await
        .expect("key should reload")
        .pop()
        .expect("key should exist");
    assert!(stored.upstream_metadata.is_none());
}
