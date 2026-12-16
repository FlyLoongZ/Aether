//! The one-import-at-a-time lease around system data imports.
//!
//! The lease itself is `aether-runtime-state`'s; what moved here is the
//! heartbeat-and-race policy around it: hold the lease, renew it on an interval,
//! and cancel the import the moment a renewal says this process no longer owns it
//! (so a replica that lost its lease cannot keep writing half an import).
//!
//! The two `cfg(test)` tests that needed an `AppState` stayed in the app, next to
//! `impl SystemHost for AppState`; the three that only exercise the race and the
//! renewal decision live here.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use aether_runtime_state::{RuntimeLockLease, RuntimeState};
use tokio::time::MissedTickBehavior;

use crate::host::SystemHost;

const ADMIN_SYSTEM_IMPORT_LOCK_KEY: &str = "admin:system:import";
const ADMIN_SYSTEM_IMPORT_LOCK_TTL: Duration = Duration::from_secs(60 * 60 * 6);
const ADMIN_SYSTEM_IMPORT_LOCK_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(60 * 5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminSystemImportLockError {
    Conflict,
    Unavailable,
    Lost,
}

#[derive(Debug, PartialEq, Eq)]
enum AdminSystemImportRaceOutcome<T> {
    OperationCompleted(T),
    LeaseLost,
}

#[derive(Debug, PartialEq, Eq)]
enum AdminSystemImportLockRenewalFailure<E> {
    Lost,
    Backend(E),
}

struct AdminSystemImportLeaseGuard {
    runtime_state: Arc<RuntimeState>,
    lease: Option<RuntimeLockLease>,
}

impl AdminSystemImportLeaseGuard {
    fn new<H: SystemHost>(host: &H, lease: RuntimeLockLease) -> Self {
        Self {
            runtime_state: host.runtime_state_handle(),
            lease: Some(lease),
        }
    }

    fn lease(&self) -> &RuntimeLockLease {
        self.lease
            .as_ref()
            .expect("admin system import lease guard must own a lease")
    }

    async fn release(&mut self) -> Result<(), AdminSystemImportLockError> {
        let Some(lease) = self.lease.clone() else {
            return Ok(());
        };
        match self.runtime_state.lock_release(&lease).await {
            Ok(true) => {
                self.lease.take();
                Ok(())
            }
            Ok(false) => {
                tracing::warn!(
                    lock_key = %lease.key,
                    "admin system import lock was no longer owned during release"
                );
                self.lease.take();
                Err(AdminSystemImportLockError::Lost)
            }
            Err(error) => {
                tracing::warn!(error = %error, "admin system import lock release failed");
                // Keep the lease in the guard so Drop can make one best-effort retry.
                Err(AdminSystemImportLockError::Lost)
            }
        }
    }
}

impl Drop for AdminSystemImportLeaseGuard {
    fn drop(&mut self) {
        let Some(lease) = self.lease.take() else {
            return;
        };
        let runtime_state = self.runtime_state.clone();
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        drop(handle.spawn(async move {
            match runtime_state.lock_release(&lease).await {
                Ok(true) => {}
                Ok(false) => tracing::warn!(
                    lock_key = %lease.key,
                    "admin system import lock was no longer owned during asynchronous release"
                ),
                Err(error) => {
                    tracing::warn!(
                        error = %error,
                        lock_key = %lease.key,
                        "admin system import lock asynchronous release failed"
                    );
                }
            }
        }));
    }
}

pub async fn try_acquire_admin_system_import_lease<H: SystemHost>(
    host: &H,
) -> Result<RuntimeLockLease, AdminSystemImportLockError> {
    match host
        .runtime()
        .lock_try_acquire(
            ADMIN_SYSTEM_IMPORT_LOCK_KEY,
            host.local_instance_id(),
            ADMIN_SYSTEM_IMPORT_LOCK_TTL,
        )
        .await
    {
        Ok(Some(lock)) => Ok(lock),
        Ok(None) => Err(AdminSystemImportLockError::Conflict),
        Err(error) => {
            tracing::warn!(error = %error, "admin system import lock acquisition failed");
            Err(AdminSystemImportLockError::Unavailable)
        }
    }
}

pub async fn release_admin_system_import_lease<H: SystemHost>(host: &H, lock: &RuntimeLockLease) {
    match host.runtime().lock_release(lock).await {
        Ok(true) => {}
        Ok(false) => tracing::warn!(
            lock_key = %lock.key,
            "admin system import lock was no longer owned during release"
        ),
        Err(error) => {
            tracing::warn!(error = %error, "admin system import lock release failed");
        }
    }
}

fn require_successful_admin_system_import_lock_renewal<E>(
    result: Result<bool, E>,
) -> Result<(), AdminSystemImportLockRenewalFailure<E>> {
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(AdminSystemImportLockRenewalFailure::Lost),
        Err(error) => Err(AdminSystemImportLockRenewalFailure::Backend(error)),
    }
}

async fn wait_for_admin_system_import_lease_loss(
    runtime_state: Arc<RuntimeState>,
    lease: RuntimeLockLease,
) {
    let mut heartbeat = tokio::time::interval(ADMIN_SYSTEM_IMPORT_LOCK_HEARTBEAT_INTERVAL);
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    heartbeat.tick().await;
    loop {
        heartbeat.tick().await;
        match require_successful_admin_system_import_lock_renewal(
            runtime_state
                .lock_renew(&lease, ADMIN_SYSTEM_IMPORT_LOCK_TTL)
                .await,
        ) {
            Ok(()) => {}
            Err(AdminSystemImportLockRenewalFailure::Lost) => {
                tracing::warn!(
                    lock_key = %lease.key,
                    fencing_token = lease.fencing_token,
                    "admin system import lock is no longer owned; cancelling the import"
                );
                return;
            }
            Err(AdminSystemImportLockRenewalFailure::Backend(error)) => {
                tracing::warn!(
                    error = %error,
                    lock_key = %lease.key,
                    fencing_token = lease.fencing_token,
                    "admin system import lock renewal failed; cancelling the import"
                );
                return;
            }
        }
    }
}

async fn race_admin_system_import_with_lease_loss<F, L, T>(
    operation: F,
    lease_loss: L,
) -> AdminSystemImportRaceOutcome<T>
where
    F: Future<Output = T>,
    L: Future<Output = ()>,
{
    tokio::pin!(operation);
    tokio::pin!(lease_loss);
    tokio::select! {
        biased;
        _ = &mut lease_loss => AdminSystemImportRaceOutcome::LeaseLost,
        result = &mut operation => AdminSystemImportRaceOutcome::OperationCompleted(result),
    }
}

pub async fn execute_admin_system_import_exclusively<H: SystemHost, F, T>(
    host: &H,
    operation: F,
) -> Result<T, AdminSystemImportLockError>
where
    F: Future<Output = T>,
{
    let lease = try_acquire_admin_system_import_lease(host).await?;
    let mut guard = AdminSystemImportLeaseGuard::new(host, lease);
    let lease_loss =
        wait_for_admin_system_import_lease_loss(guard.runtime_state.clone(), guard.lease().clone());

    match race_admin_system_import_with_lease_loss(operation, lease_loss).await {
        AdminSystemImportRaceOutcome::OperationCompleted(result) => {
            guard.release().await?;
            Ok(result)
        }
        AdminSystemImportRaceOutcome::LeaseLost => Err(AdminSystemImportLockError::Lost),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct DropSignal(Arc<AtomicBool>);

    impl Drop for DropSignal {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn admin_system_import_lock_renewal_requires_current_ownership() {
        assert_eq!(
            require_successful_admin_system_import_lock_renewal::<Infallible>(Ok(true)),
            Ok(())
        );
        assert_eq!(
            require_successful_admin_system_import_lock_renewal::<Infallible>(Ok(false)),
            Err(AdminSystemImportLockRenewalFailure::Lost)
        );
        assert_eq!(
            require_successful_admin_system_import_lock_renewal(Err("runtime state unavailable")),
            Err(AdminSystemImportLockRenewalFailure::Backend(
                "runtime state unavailable"
            ))
        );
    }

    #[tokio::test]
    async fn admin_system_import_operation_is_cancelled_when_lease_is_lost() {
        let dropped = Arc::new(AtomicBool::new(false));
        let operation_dropped = dropped.clone();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let operation = async move {
            let _drop_signal = DropSignal(operation_dropped);
            let _ = started_tx.send(());
            std::future::pending::<()>().await;
        };
        let lease_loss = async move {
            started_rx
                .await
                .expect("operation should be polled before reporting lease loss");
        };

        let outcome = race_admin_system_import_with_lease_loss(operation, lease_loss).await;

        assert_eq!(outcome, AdminSystemImportRaceOutcome::LeaseLost);
        assert!(dropped.load(Ordering::SeqCst));
    }
}
