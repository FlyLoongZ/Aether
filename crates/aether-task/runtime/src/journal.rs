//! The task-run journal: *when* a run row is written, and *what it says*.
//!
//! The runtime owns the policy — a worker boot is written once per task and not
//! per gateway instance, a progress update only touches the columns the worker
//! owns, a failed write is logged and swallowed because a task must not die
//! because its history row would not save. The host owns the *where*: which
//! database, which connection pool, whether there is a writer at all.
//!
//! [`BackgroundTaskJournal`] is that seam. It is deliberately shaped like the
//! storage it fronts (`aether_data_contracts`' background-task repository:
//! upsert a run, apply a progress update, append an event) so that a host
//! implements it with three one-line delegations instead of inventing a
//! translation layer.

use aether_contracts::ContractError;
use aether_data_contracts::repository::background_tasks::{
    BackgroundTaskKind, BackgroundTaskStatus, StoredBackgroundTaskEvent, StoredBackgroundTaskRun,
    UpdateBackgroundTaskRunProgress, UpsertBackgroundTaskEvent, UpsertBackgroundTaskRun,
};
use aether_runtime::task::spawn_named;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::task::JoinHandle;
use tracing::warn;
use uuid::Uuid;

/// Run ids are stored in a fixed-width column.
const BACKGROUND_TASK_RUN_ID_MAX_BYTES: usize = 64;
/// How much of the digest survives truncation of an oversized run id.
const WORKER_BOOT_RUN_ID_HASH_HEX_BYTES: usize = 20;

/// Where a host keeps background-task runs and their events.
///
/// The three methods are the three writes the runtime performs, no more:
/// create/refresh a run row, apply a worker-owned progress update, append an
/// event. Each one has exactly one caller in this crate, so a host can answer
/// them with a direct delegation to its repository.
#[async_trait]
pub trait BackgroundTaskJournal {
    /// Create or refresh the row for a run. `Ok(None)` means the host has no
    /// writer configured, which callers treat as "history is disabled".
    async fn upsert_run(
        &self,
        run: UpsertBackgroundTaskRun,
    ) -> Result<Option<StoredBackgroundTaskRun>, ContractError>;

    /// Apply `update` and answer with the row *as it stands afterwards*.
    ///
    /// The re-read is part of the contract rather than a fourth method: the
    /// repository reports only whether the update applied, and "did not apply"
    /// is ambiguous — the run may be gone, or already terminal. Reading back is
    /// the only way to tell those apart, and only the host knows how to do it.
    async fn update_run(
        &self,
        update: UpdateBackgroundTaskRunProgress,
    ) -> Result<Option<StoredBackgroundTaskRun>, ContractError>;

    /// Append an event to a run's history. `Ok(None)` means no writer.
    async fn append_event(
        &self,
        event: UpsertBackgroundTaskEvent,
    ) -> Result<Option<StoredBackgroundTaskEvent>, ContractError>;
}

fn build_worker_boot_run_id(task_key: &str) -> String {
    let full_run_id = format!("boot:{task_key}");
    if full_run_id.len() <= BACKGROUND_TASK_RUN_ID_MAX_BYTES {
        return full_run_id;
    }

    let digest_hex = hex::encode(Sha256::digest(full_run_id.as_bytes()));
    let suffix = &digest_hex[..WORKER_BOOT_RUN_ID_HASH_HEX_BYTES];
    let mut prefix_bytes = BACKGROUND_TASK_RUN_ID_MAX_BYTES - 1 - WORKER_BOOT_RUN_ID_HASH_HEX_BYTES;
    while !full_run_id.is_char_boundary(prefix_bytes) {
        prefix_bytes -= 1;
    }

    format!("{}~{suffix}", &full_run_id[..prefix_bytes])
}

fn build_worker_boot_run(
    task_key: &str,
    kind: BackgroundTaskKind,
    trigger: &str,
    now: DateTime<Utc>,
) -> UpsertBackgroundTaskRun {
    UpsertBackgroundTaskRun {
        id: build_worker_boot_run_id(task_key),
        task_key: task_key.to_string(),
        kind,
        trigger: trigger.to_string(),
        status: BackgroundTaskStatus::Running,
        attempt: 1,
        max_attempts: 1,
        // This row represents the logical worker registration shared by every gateway.
        // A supervisor starting does not mean that instance owns the singleton lease.
        owner_instance: None,
        progress_percent: 0,
        progress_message: Some("worker registered".to_string()),
        payload_json: None,
        result_json: None,
        error_message: None,
        cancel_requested: false,
        created_by: Some("system".to_string()),
        created_at: now,
        started_at: Some(now),
        finished_at: None,
        updated_at: now,
    }
}

/// Persist a run row, logging (and swallowing) a storage failure.
///
/// `None` means either the write failed or there is no writer; both mean the
/// caller should not expect history to exist for this run.
pub async fn upsert_run_with_logging<J: BackgroundTaskJournal + ?Sized>(
    journal: &J,
    run: UpsertBackgroundTaskRun,
) -> Option<StoredBackgroundTaskRun> {
    match journal.upsert_run(run).await {
        Ok(result) => result,
        Err(_) => {
            warn!(
                error_category = "task_run_persistence_failed",
                "failed to upsert background task run"
            );
            None
        }
    }
}

/// Apply a worker-owned progress update, logging (and swallowing) a failure.
pub async fn update_run_status<J: BackgroundTaskJournal + ?Sized>(
    journal: &J,
    run_id: &str,
    status: BackgroundTaskStatus,
    progress_percent: Option<u16>,
    progress_message: Option<String>,
    result_json: Option<Value>,
    error_message: Option<String>,
    started_at: Option<DateTime<Utc>>,
    finished_at: Option<DateTime<Utc>>,
) -> Option<StoredBackgroundTaskRun> {
    // Update only the columns this worker owns. Writing the whole row back from a
    // snapshot read earlier would restore `cancel_requested = false` after an
    // admin cancelled the run, and could move a terminal run back to `running`.
    let update = UpdateBackgroundTaskRunProgress {
        run_id: run_id.to_string(),
        status,
        progress_percent: progress_percent.map(|value| value.min(100)),
        progress_message,
        result_json,
        error_message,
        started_at,
        finished_at,
        updated_at: Utc::now(),
    };
    match journal.update_run(update).await {
        Ok(result) => result,
        Err(_) => {
            warn!(
                error_category = "task_run_persistence_failed",
                "failed to update background task run"
            );
            None
        }
    }
}

/// Append one event to a run's history, logging (and swallowing) a failure.
pub async fn append_event_with_logging<J: BackgroundTaskJournal + ?Sized>(
    journal: &J,
    run_id: &str,
    event_type: &str,
    message: &str,
    payload_json: Option<Value>,
) {
    let event = UpsertBackgroundTaskEvent {
        id: Uuid::new_v4().to_string(),
        run_id: run_id.to_string(),
        event_type: event_type.to_string(),
        message: message.to_string(),
        payload_json,
        created_at: Utc::now(),
    };
    if journal.append_event(event).await.is_err() {
        warn!(
            error_category = "task_event_persistence_failed",
            run_id = %run_id,
            "failed to upsert background task event"
        );
    }
}

/// Record that a worker supervisor started, as one logical row per task.
///
/// The run id is derived from the task key alone, so every gateway instance
/// updates the same row instead of claiming a run of its own.
pub fn spawn_record_worker_boot<J>(
    journal: J,
    task_key: &'static str,
    kind: BackgroundTaskKind,
    trigger: &'static str,
) -> JoinHandle<()>
where
    J: BackgroundTaskJournal + Send + Sync + 'static,
{
    spawn_named("task-runtime-record-worker-boot", async move {
        let now = Utc::now();
        let run = build_worker_boot_run(task_key, kind, trigger, now);
        let run_id = run.id.clone();
        if upsert_run_with_logging(&journal, run).await.is_none() {
            return;
        }
        append_event_with_logging(
            &journal,
            &run_id,
            "worker_boot",
            "background worker supervisor started",
            None,
        )
        .await;
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use aether_data_contracts::repository::background_tasks::{
        BackgroundTaskKind, BackgroundTaskStatus, StoredBackgroundTaskEvent,
        StoredBackgroundTaskRun, UpdateBackgroundTaskRunProgress, UpsertBackgroundTaskEvent,
        UpsertBackgroundTaskRun,
    };
    use async_trait::async_trait;

    use super::{
        append_event_with_logging, build_worker_boot_run, build_worker_boot_run_id,
        spawn_record_worker_boot, update_run_status, upsert_run_with_logging,
        BackgroundTaskJournal, BACKGROUND_TASK_RUN_ID_MAX_BYTES,
    };

    fn ts_secs(secs: i64) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0).expect("valid test instant")
    }

    /// A journal that keeps what it was handed, so a test can assert on the
    /// exact rows the runtime would have written.
    #[derive(Default)]
    struct RecordingJournal {
        runs: Arc<Mutex<Vec<UpsertBackgroundTaskRun>>>,
        updates: Arc<Mutex<Vec<UpdateBackgroundTaskRunProgress>>>,
        events: Arc<Mutex<Vec<UpsertBackgroundTaskEvent>>>,
        fail: bool,
    }

    #[async_trait]
    impl BackgroundTaskJournal for RecordingJournal {
        async fn upsert_run(
            &self,
            run: UpsertBackgroundTaskRun,
        ) -> Result<Option<StoredBackgroundTaskRun>, aether_contracts::ContractError> {
            if self.fail {
                return Err(aether_contracts::ContractError::Internal(
                    "journal unavailable".to_string(),
                ));
            }
            let stored = StoredBackgroundTaskRun {
                id: run.id.clone(),
                task_key: run.task_key.clone(),
                kind: run.kind,
                trigger: run.trigger.clone(),
                status: run.status,
                attempt: run.attempt,
                max_attempts: run.max_attempts,
                owner_instance: run.owner_instance.clone(),
                progress_percent: run.progress_percent,
                progress_message: run.progress_message.clone(),
                payload_json: run.payload_json.clone(),
                result_json: run.result_json.clone(),
                error_message: run.error_message.clone(),
                cancel_requested: run.cancel_requested,
                created_by: run.created_by.clone(),
                created_at: run.created_at,
                started_at: run.started_at,
                finished_at: run.finished_at,
                updated_at: run.updated_at,
            };
            self.runs.lock().expect("runs lock").push(run);
            Ok(Some(stored))
        }

        async fn update_run(
            &self,
            update: UpdateBackgroundTaskRunProgress,
        ) -> Result<Option<StoredBackgroundTaskRun>, aether_contracts::ContractError> {
            if self.fail {
                return Err(aether_contracts::ContractError::Internal(
                    "journal unavailable".to_string(),
                ));
            }
            self.updates.lock().expect("updates lock").push(update);
            Ok(None)
        }

        async fn append_event(
            &self,
            event: UpsertBackgroundTaskEvent,
        ) -> Result<Option<StoredBackgroundTaskEvent>, aether_contracts::ContractError> {
            if self.fail {
                return Err(aether_contracts::ContractError::Internal(
                    "journal unavailable".to_string(),
                ));
            }
            self.events.lock().expect("events lock").push(event);
            Ok(None)
        }
    }

    #[test]
    fn worker_boot_run_id_is_keyed_only_by_task() {
        assert_eq!(
            build_worker_boot_run_id("usage.queue.worker"),
            "boot:usage.queue.worker"
        );
    }

    #[test]
    fn worker_boot_run_id_preserves_exact_database_limit() {
        let task_key = "t".repeat(BACKGROUND_TASK_RUN_ID_MAX_BYTES - "boot:".len());
        let run_id = build_worker_boot_run_id(&task_key);

        assert_eq!(run_id.len(), BACKGROUND_TASK_RUN_ID_MAX_BYTES);
        assert_eq!(run_id, format!("boot:{task_key}"));
    }

    #[test]
    fn worker_boot_run_id_compacts_oversized_values_deterministically() {
        let task_key = "worker-task-".repeat(8);
        let first = build_worker_boot_run_id(&task_key);
        let second = build_worker_boot_run_id(&task_key);

        assert!(first.len() <= BACKGROUND_TASK_RUN_ID_MAX_BYTES);
        assert_eq!(first, second);
        assert!(first.starts_with("boot:worker-task-"));
        assert!(first.contains('~'));
    }

    #[test]
    fn worker_boot_run_id_hash_distinguishes_shared_long_prefixes() {
        let shared_prefix = "worker-task-with-a-very-long-shared-prefix-".repeat(2);
        let first = build_worker_boot_run_id(&format!("{shared_prefix}a"));
        let second = build_worker_boot_run_id(&format!("{shared_prefix}b"));

        assert_ne!(first, second);
    }

    #[test]
    fn worker_boot_run_id_handles_unicode_at_truncation_boundary() {
        let run_id = build_worker_boot_run_id(&"后台任务".repeat(16));

        assert!(run_id.len() <= BACKGROUND_TASK_RUN_ID_MAX_BYTES);
        assert!(run_id.is_char_boundary(run_id.len()));
        assert!(run_id.starts_with("boot:后台任务"));
    }

    #[test]
    fn worker_boot_run_is_a_gateway_neutral_logical_registration() {
        let run = build_worker_boot_run(
            "usage.queue.worker",
            BackgroundTaskKind::Daemon,
            "daemon",
            ts_secs(123),
        );

        assert_eq!(run.id, "boot:usage.queue.worker");
        assert_eq!(run.status, BackgroundTaskStatus::Running);
        assert_eq!(run.owner_instance, None);
        assert_eq!(run.progress_message.as_deref(), Some("worker registered"));
        assert_eq!(run.created_at, ts_secs(123));
        assert_eq!(run.started_at, Some(ts_secs(123)));
        assert_eq!(run.updated_at, ts_secs(123));
    }

    #[tokio::test]
    async fn worker_boot_recording_writes_the_run_and_one_event() {
        let journal = RecordingJournal::default();
        let runs = journal.runs.clone();
        let events = journal.events.clone();

        spawn_record_worker_boot(
            journal,
            "usage.queue.worker",
            BackgroundTaskKind::Daemon,
            "daemon",
        )
        .await
        .expect("worker boot recorder should finish");

        let runs = runs.lock().expect("runs lock");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].id, "boot:usage.queue.worker");
        assert_eq!(runs[0].owner_instance, None);
        drop(runs);

        let events = events.lock().expect("events lock");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "worker_boot");
        assert!(events[0].payload_json.is_none());
    }

    #[tokio::test]
    async fn a_failing_journal_never_propagates_into_the_caller() {
        let journal = RecordingJournal {
            fail: true,
            ..RecordingJournal::default()
        };
        let runs = journal.runs.clone();
        let updates = journal.updates.clone();
        let events = journal.events.clone();

        let upserted = upsert_run_with_logging(
            &journal,
            build_worker_boot_run(
                "usage.queue.worker",
                BackgroundTaskKind::Daemon,
                "daemon",
                ts_secs(1),
            ),
        )
        .await;
        assert!(upserted.is_none());

        let updated = update_run_status(
            &journal,
            "boot:usage.queue.worker",
            BackgroundTaskStatus::Failed,
            Some(101),
            None,
            None,
            None,
            None,
            None,
        )
        .await;
        assert!(updated.is_none());

        // The runtime swallows the event failure: the call returns, nothing
        // panics, and no caller has to branch on history being available.
        append_event_with_logging(&journal, "run", "worker_boot", "message", None).await;

        assert!(runs.lock().expect("runs lock").is_empty());
        assert!(updates.lock().expect("updates lock").is_empty());
        assert!(events.lock().expect("events lock").is_empty());
    }

    #[tokio::test]
    async fn progress_updates_are_clamped_to_the_percentage_range() {
        let journal = RecordingJournal::default();
        let updates = journal.updates.clone();

        update_run_status(
            &journal,
            "run-1",
            BackgroundTaskStatus::Succeeded,
            Some(101),
            None,
            None,
            None,
            None,
            None,
        )
        .await;

        let updates = updates.lock().expect("updates lock");
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].progress_percent, Some(100));
    }
}
