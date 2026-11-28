//! The backup tests that assert *this process's* behaviour.
//!
//! Everything pure moved with the code to `aether-gateway-backup` (the envelope,
//! the config parser, the schedule arithmetic, the scope vocabulary, the object
//! store, the lock/race decisions and the run-payload shaping). What is left
//! here needs an `AppState`: the system-import overlap, the legacy-secret
//! migration on config load, the background-task storage precondition, the
//! active-run detection against a seeded repository, the slot record, and the
//! two restore entry points.

use std::sync::Arc;

use aether_crypto::DEVELOPMENT_ENCRYPTION_KEY;
use aether_data_contracts::repository::background_tasks::{
    BackgroundTaskKind, BackgroundTaskStatus, StoredBackgroundTaskRun,
};
use aether_data_memory::background_tasks::InMemoryBackgroundTaskRepository;
use aether_gateway_backup::scopes::BackupScope;
use aether_gateway_backup::task::{
    S3_BACKUP_ACTIVE_TASK_STALE_AFTER_SECS, S3_BACKUP_INTERNAL_ERROR_DETAIL,
};
use aether_gateway_backup::S3_BACKUP_LAST_SLOT_KEY;
use chrono::Utc;
use serde_json::json;

use crate::backup::apply_restored_backup;
use crate::handlers::shared::decrypt_system_config_secret;
use crate::state::AppState;
use crate::test_support::DEV_ENCRYPTION_KEY;
use aether_gateway_backup::executor::encrypt_backup_bytes;
use aether_gateway_backup::task::{
    build_s3_backup_payload_exclusively, has_active_s3_backup_task, load_s3_backup_config_values,
    record_scheduled_backup_slot, start_s3_backup_task,
};
use aether_gateway_backup::{
    restore_backup_json, BackupDecryptionKey, BackupRestoreLimits, BackupRestoreScope,
    RestoredBackupJson,
};
use aether_gateway_data::GatewayDataState;
use aether_task_runtime::registry::TASK_KEY_SYSTEM_S3_BACKUP;

/// Seals a system-config secret the way an administrator's save would.
fn seal_system_config_secret(plaintext: &str) -> String {
    aether_system_config::encrypt_system_config_secret(
        &crate::test_support::FixtureKeyRing,
        "backup_s3_secret_access_key",
        plaintext,
    )
    .expect("system config secret should seal")
}

fn valid_s3_backup_config_values() -> Vec<(String, serde_json::Value)> {
    vec![
        (
            "backup_s3_endpoint".to_string(),
            serde_json::json!("https://s3.example.com"),
        ),
        (
            "backup_s3_bucket".to_string(),
            serde_json::json!("aether-backups"),
        ),
        ("backup_s3_prefix".to_string(), serde_json::json!("prod/")),
        (
            "backup_s3_access_key_id".to_string(),
            serde_json::json!("access-key-id"),
        ),
        (
            "backup_s3_secret_access_key".to_string(),
            serde_json::json!(seal_system_config_secret("secret")),
        ),
    ]
}

fn stored_s3_backup_run(status: BackgroundTaskStatus) -> StoredBackgroundTaskRun {
    let now = Utc::now();
    StoredBackgroundTaskRun {
        id: "existing-s3-backup-run".to_string(),
        task_key: TASK_KEY_SYSTEM_S3_BACKUP.to_string(),
        kind: BackgroundTaskKind::Scheduled,
        trigger: "manual".to_string(),
        status,
        attempt: 1,
        max_attempts: 1,
        owner_instance: Some("test-instance".to_string()),
        progress_percent: 5,
        progress_message: Some("running".to_string()),
        payload_json: None,
        result_json: None,
        error_message: None,
        cancel_requested: false,
        created_by: Some("admin".to_string()),
        created_at: now,
        started_at: Some(now),
        finished_at: None,
        updated_at: now,
    }
}

fn authenticated_users_backup() -> RestoredBackupJson {
    let object_key = "prod/aether-users-backup-20260830-120000.json.zst.aes256gcm";
    let compressed = zstd::stream::encode_all(
        serde_json::to_vec(&json!({
            "version": "1.7",
            "exported_at": "2026-08-30T12:00:00Z",
            "users": [],
            "standalone_keys": [],
        }))
        .expect("test backup should serialize")
        .as_slice(),
        0,
    )
    .expect("test backup should compress");
    let (envelope, _) = encrypt_backup_bytes(DEVELOPMENT_ENCRYPTION_KEY, object_key, &compressed)
        .expect("test backup should encrypt");
    restore_backup_json(
        object_key,
        &envelope,
        &[BackupDecryptionKey::current(DEVELOPMENT_ENCRYPTION_KEY)
            .expect("test restore key should build")],
        BackupRestoreLimits::default(),
    )
    .expect("test backup should authenticate")
}

#[tokio::test]
async fn authenticated_backup_cannot_be_applied_to_a_different_scope() {
    let restored = authenticated_users_backup();

    let error = apply_restored_backup(
        &AppState::new().expect("test state should build"),
        restored,
        BackupRestoreScope::Config,
        None,
    )
    .await
    .expect_err("scope mismatch must fail before database access");

    assert_eq!(
        error.to_string(),
        "backup database apply failed: authenticated users backup cannot be applied to config scope"
    );
}

#[tokio::test]
async fn authenticated_backup_apply_uses_the_shared_system_import_lock() {
    let app = AppState::new().expect("test state should build");
    let lock = crate::admin_api::try_acquire_admin_system_import_lease(&app)
        .await
        .expect("test should acquire the shared import lease");

    let error = apply_restored_backup(
        &app,
        authenticated_users_backup(),
        BackupRestoreScope::Users,
        None,
    )
    .await
    .expect_err("restore must not interleave with another system import");

    assert_eq!(
        error.to_string(),
        "backup database apply failed: another system import or restore is already running"
    );
    crate::admin_api::release_admin_system_import_lease(&app, &lock).await;
}

#[tokio::test]
async fn s3_backup_snapshot_refuses_to_overlap_system_import() {
    let app = AppState::new().expect("app state should build");
    let lease = crate::admin_api::try_acquire_admin_system_import_lease(&app)
        .await
        .expect("test should acquire the system import lease");

    let error = build_s3_backup_payload_exclusively(&app, BackupScope::Config)
        .await
        .expect_err("backup snapshot must not overlap a system import");

    crate::admin_api::release_admin_system_import_lease(&app, &lease).await;
    assert_eq!(error.status(), axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(error.detail(), S3_BACKUP_INTERNAL_ERROR_DETAIL);
}

#[tokio::test]
async fn legacy_plaintext_s3_secret_is_migrated_when_config_loads() {
    let plaintext = "legacy-s3-secret-access-key";
    let mut entries = valid_s3_backup_config_values();
    entries
        .iter_mut()
        .find(|(key, _)| key == "backup_s3_secret_access_key")
        .expect("secret config fixture should exist")
        .1 = serde_json::json!(plaintext);
    let app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY)
                .with_system_config_values_for_tests(entries),
        );

    let values = load_s3_backup_config_values(&app)
        .await
        .expect("legacy S3 config should load");
    assert_eq!(
        values.get("backup_s3_secret_access_key"),
        Some(&serde_json::json!(plaintext))
    );

    let stored = app
        .read_system_config_json_value_strong("backup_s3_secret_access_key")
        .await
        .expect("stored S3 secret should read")
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .expect("stored S3 secret should remain a string");
    assert_ne!(stored, plaintext);
    assert_eq!(
        decrypt_system_config_secret(&app, "backup_s3_secret_access_key", &stored)
            .expect("migrated S3 secret should decrypt"),
        plaintext
    );
}

#[tokio::test]
async fn undecryptable_s3_secret_fails_closed() {
    let plaintext = "s3-secret-from-unavailable-key";
    let ciphertext = aether_system_config::encrypt_system_config_secret(
        &aether_system_config::test_support::TestHost::with_key("unavailable-s3-key"),
        "backup_s3_secret_access_key",
        plaintext,
    )
    .expect("unknown-key fixture should seal");
    let mut entries = valid_s3_backup_config_values();
    entries
        .iter_mut()
        .find(|(key, _)| key == "backup_s3_secret_access_key")
        .expect("secret config fixture should exist")
        .1 = serde_json::json!(ciphertext.clone());
    let app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY)
                .with_system_config_values_for_tests(entries),
        );

    let error = load_s3_backup_config_values(&app)
        .await
        .expect_err("unknown-key S3 ciphertext must fail closed");
    let error_text = error.to_string();
    assert!(!error_text.contains(plaintext));
    assert!(!error_text.contains(&ciphertext));
    assert_eq!(
        app.read_system_config_json_value_strong("backup_s3_secret_access_key")
            .await
            .expect("stored S3 secret should read"),
        Some(serde_json::json!(ciphertext))
    );
}

#[tokio::test]
async fn start_s3_backup_task_rejects_missing_bucket_for_manual_run() {
    let app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::disabled().with_system_config_values_for_tests(vec![(
                "backup_s3_endpoint".to_string(),
                serde_json::json!("https://s3.example.com"),
            )]),
        );

    let err = start_s3_backup_task(app, "manual", Some("admin-user-123"))
        .await
        .expect_err("missing bucket should reject the backup run");

    assert_eq!(err.status(), axum::http::StatusCode::BAD_REQUEST);
    assert!(err.to_string().contains("Bucket"));
}

#[tokio::test]
async fn start_s3_backup_task_requires_background_task_storage() {
    let app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY)
                .with_system_config_values_for_tests(valid_s3_backup_config_values()),
        );

    let err = start_s3_backup_task(app, "manual", Some("admin-user-123"))
        .await
        .expect_err("manual backup should require observable background task storage");

    assert_eq!(err.status(), axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert!(err.to_string().contains("后台任务存储"));
}

#[tokio::test]
async fn start_s3_backup_task_rejects_when_same_task_is_active() {
    let repository = Arc::new(InMemoryBackgroundTaskRepository::seed_runs([
        stored_s3_backup_run(BackgroundTaskStatus::Running),
    ]));
    let app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::disabled()
                .with_encryption_key_for_tests(DEV_ENCRYPTION_KEY)
                .with_system_config_values_for_tests(valid_s3_backup_config_values())
                .with_background_task_repository_for_tests(repository),
        );

    let err = start_s3_backup_task(app, "manual", Some("admin-user-123"))
        .await
        .expect_err("manual backup should reject duplicate active runs");

    assert_eq!(err.status(), axum::http::StatusCode::CONFLICT);
    assert!(err.to_string().contains("已有 S3 备份任务正在执行"));
}

#[tokio::test]
async fn active_s3_backup_detection_blocks_queued_runs() {
    let repository = Arc::new(InMemoryBackgroundTaskRepository::seed_runs([
        stored_s3_backup_run(BackgroundTaskStatus::Queued),
    ]));
    let app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::disabled().with_background_task_repository_for_tests(repository),
        );

    assert!(has_active_s3_backup_task(&app)
        .await
        .expect("active task lookup should succeed"));
}

#[tokio::test]
async fn active_s3_backup_detection_ignores_cancelled_and_stale_runs() {
    let now = Utc::now();
    let mut stale = stored_s3_backup_run(BackgroundTaskStatus::Running);
    stale.id = "stale-s3-backup-run".to_string();
    stale.updated_at =
        now - chrono::Duration::seconds(
            i64::try_from(S3_BACKUP_ACTIVE_TASK_STALE_AFTER_SECS).unwrap_or(i64::MAX),
        ) - chrono::Duration::seconds(1);
    let mut cancelled = stored_s3_backup_run(BackgroundTaskStatus::Queued);
    cancelled.id = "cancelled-s3-backup-run".to_string();
    cancelled.cancel_requested = true;
    let repository = Arc::new(InMemoryBackgroundTaskRepository::seed_runs([
        stale, cancelled,
    ]));
    let app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::disabled().with_background_task_repository_for_tests(repository),
        );

    assert!(!has_active_s3_backup_task(&app)
        .await
        .expect("active task lookup should succeed"));
}

#[tokio::test]
async fn record_scheduled_backup_slot_updates_system_config() {
    let app = AppState::new()
        .expect("app state should build")
        .with_data_state_for_tests(
            GatewayDataState::disabled()
                .with_system_config_values_for_tests(Vec::<(String, serde_json::Value)>::new()),
        );

    record_scheduled_backup_slot(&app, "days:2026-05-24T19:00:00Z")
        .await
        .expect("slot record should write system config");

    assert_eq!(
        app.read_system_config_json_value(S3_BACKUP_LAST_SLOT_KEY)
            .await
            .expect("slot config should be readable"),
        Some(serde_json::json!("days:2026-05-24T19:00:00Z"))
    );
}
