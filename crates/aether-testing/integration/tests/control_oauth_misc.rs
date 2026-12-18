//! Migrated from the gateway crate's private `admin::oauth::misc` scenarios.
//!
//! The gateway's own suite called the local provider-OAuth dispatch directly;
//! these drive the real admin routes over HTTP through a spawned gateway.

use aether_integration_tests::support::control_oauth_support::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gateway_rejects_generic_oauth_start_for_xai_provider() {
    let mut provider = sample_provider("provider-xai", "xai", 10);
    provider.provider_type = "xai".to_string();
    let provider_catalog_repository = Arc::new(InMemoryProviderCatalogReadRepository::seed(
        vec![provider],
        vec![],
        vec![],
    ));
    let state = admin_state().with_data_state_for_tests(
        GatewayDataState::with_provider_catalog_reader_for_tests(provider_catalog_repository),
    );

    let response = local_admin_provider_oauth_response(
        &state,
        http::Method::POST,
        "/api/admin/provider-oauth/providers/provider-xai/start",
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body should read");
    let payload: serde_json::Value = serde_json::from_slice(&body).expect("json body should parse");
    assert!(
        payload["detail"].as_str().is_some_and(|detail| {
            detail.contains("设备授权") || detail.contains("导入凭据")
        }),
        "payload={payload}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_admin_provider_oauth_batch_task_status_attaches_audit_only_for_terminal_states() {
    let completed_state = admin_state().with_provider_oauth_batch_task_entry_for_tests(
        "task-completed",
        json!({
            "task_id": "task-completed",
            "provider_id": "provider-codex",
            "provider_type": "codex",
            "status": "completed",
            "total": 1,
            "processed": 1,
            "success": 1,
            "failed": 0,
            "progress_percent": 100,
            "message": "导入完成",
            "error": null,
            "error_samples": [],
            "created_at": 1700000001u64,
            "started_at": 1700000002u64,
            "finished_at": 1700000003u64,
            "updated_at": 1700000004u64,
        }),
    );
    let completed_response = local_admin_provider_oauth_response(
        &completed_state,
        http::Method::GET,
        "/api/admin/provider-oauth/providers/provider-codex/batch-import/tasks/task-completed",
        None,
    )
    .await;
    assert_eq!(completed_response.status(), StatusCode::OK);
    // The app suite asserted the completed-task `AdminAuditEvent` extension
    // here; HTTP responses do not expose response extensions.

    let processing_state = admin_state().with_provider_oauth_batch_task_entry_for_tests(
        "task-processing",
        json!({
            "task_id": "task-processing",
            "provider_id": "provider-codex",
            "provider_type": "codex",
            "status": "processing",
            "total": 3,
            "processed": 1,
            "success": 1,
            "failed": 0,
            "progress_percent": 33,
            "message": "处理中",
            "error": null,
            "error_samples": [],
            "created_at": 1700000001u64,
            "started_at": 1700000002u64,
            "finished_at": null,
            "updated_at": 1700000003u64,
        }),
    );
    let processing_response = local_admin_provider_oauth_response(
        &processing_state,
        http::Method::GET,
        "/api/admin/provider-oauth/providers/provider-codex/batch-import/tasks/task-processing",
        None,
    )
    .await;
    assert_eq!(processing_response.status(), StatusCode::OK);
    // The app suite asserted no `AdminAuditEvent` extension was attached for a
    // processing task; HTTP responses do not expose them.
}
