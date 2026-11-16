//! The backup schedule worker: one tick per minute, one run per due slot.
//!
//! This is the policy half: the interval, the slot comparison, the last-slot
//! read and the submission. Supervision (singleton lease, renewal, restart
//! after loss) is the app's `task_runtime::spawn_singleton_worker`, which holds
//! the process's supervisor metrics; the app calls [`s3_backup_schedule_loop`]
//! from there.
//!
//! The task key lives in `aether-task-runtime`'s registry, so the supervisor's
//! task table and this loop cannot drift apart.

use std::time::Duration;

use aether_contracts::ContractError;
use chrono::{DateTime, Utc};
use tracing::warn;

use crate::config::S3BackupConfig;
use crate::host::BackupHost;

pub const S3_BACKUP_WORKER_TASK_KEY: &str = aether_task_runtime::TASK_KEY_SYSTEM_S3_BACKUP_WORKER;
const S3_BACKUP_WORKER_INTERVAL: Duration = Duration::from_secs(60);

pub fn should_start_scheduled_backup(last_slot: Option<&str>, current_slot: &str) -> bool {
    last_slot != Some(current_slot)
}

/// The schedule loop the app's singleton supervisor drives.
///
/// Takes the host by value because the loop outlives the caller; `H: Clone`
/// because a tick submits the run with its own copy.
pub async fn s3_backup_schedule_loop<H>(state: H)
where
    H: BackupHost + Clone + 'static,
{
    let mut interval = tokio::time::interval(S3_BACKUP_WORKER_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    interval.tick().await;
    loop {
        interval.tick().await;
        if run_s3_backup_schedule_tick(&state, Utc::now())
            .await
            .is_err()
        {
            warn!(
                error_category = "schedule_tick_failed",
                "S3 backup schedule tick failed"
            );
        }
    }
}

async fn run_s3_backup_schedule_tick<H>(state: &H, now: DateTime<Utc>) -> Result<(), ContractError>
where
    H: BackupHost + Clone + 'static,
{
    let values = match crate::task::load_s3_backup_config_values(state).await {
        Ok(values) => values,
        Err(_) => {
            warn!(
                error_category = "config_load_failed",
                "S3 backup schedule config load failed"
            );
            return Ok(());
        }
    };
    let config = match S3BackupConfig::from_json_map(&values) {
        Ok(config) => config,
        Err(_) => {
            warn!(
                error_category = "config_invalid",
                "S3 backup schedule config is invalid"
            );
            return Ok(());
        }
    };
    if !config.enabled {
        return Ok(());
    }
    let Some(slot) = config.schedule.due_slot(now) else {
        return Ok(());
    };
    let last_slot = read_last_backup_slot(state).await?;
    if !should_start_scheduled_backup(last_slot.as_deref(), &slot) {
        return Ok(());
    }

    match crate::task::start_s3_backup_task_for_schedule(state.clone(), slot).await {
        Ok(_) => {}
        Err(_) => {
            warn!(
                error_category = "task_submission_failed",
                "S3 backup scheduled task submission failed"
            );
        }
    }
    Ok(())
}

async fn read_last_backup_slot<H>(state: &H) -> Result<Option<String>, ContractError>
where
    H: BackupHost,
{
    Ok(state
        .read_system_config_value(crate::S3_BACKUP_LAST_SLOT_KEY)
        .await?
        .and_then(|value| value.as_str().map(str::trim).map(str::to_string))
        .filter(|value| !value.is_empty()))
}

#[cfg(test)]
mod tests {
    use aether_task_runtime::{task_definition, TASK_KEY_SYSTEM_S3_BACKUP};

    #[test]
    fn backup_worker_skips_already_recorded_slot() {
        let slot = "days:2026-05-23T19:00:00Z";

        assert!(super::should_start_scheduled_backup(
            Some("days:2026-05-22T19:00:00Z"),
            slot
        ));
        assert!(!super::should_start_scheduled_backup(Some(slot), slot));
    }

    #[test]
    fn backup_worker_has_distinct_supervisor_task_key() {
        assert_ne!(super::S3_BACKUP_WORKER_TASK_KEY, TASK_KEY_SYSTEM_S3_BACKUP);
        assert!(task_definition(super::S3_BACKUP_WORKER_TASK_KEY).is_some());
    }
}
