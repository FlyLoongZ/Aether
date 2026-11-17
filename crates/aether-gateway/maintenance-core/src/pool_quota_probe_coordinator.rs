//! The in-process coordinator that coalesces pool-quota probes per provider.
//!
//! It is a `Mutex<HashMap>` and three counters: no host, no I/O, no clock. It lived
//! in the app's maintenance tree because that is where the probe loop is, which
//! made `state` import `maintenance` just to name the field type shipped with
//! `AppState`.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

/// How many providers the local coordinator will track before rejecting.
const POOL_QUOTA_PROBE_LOCAL_MAX_PROVIDERS: usize = 1024;

#[derive(Debug)]
pub struct PoolQuotaProbeReplenishCoordinator {
    capacity: usize,
    state: Mutex<PoolQuotaProbeReplenishState>,
}

#[derive(Debug, Default)]
struct PoolQuotaProbeReplenishState {
    providers: HashMap<String, PoolQuotaProbeReplenishEntry>,
    started_total: u64,
    coalesced_total: u64,
    capacity_rejected_total: u64,
}

#[derive(Debug)]
struct PoolQuotaProbeReplenishEntry {
    identity: Arc<()>,
    pending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolQuotaProbeReplenishSnapshot {
    pub capacity: usize,
    pub active: usize,
    pub started_total: u64,
    pub coalesced_total: u64,
    pub capacity_rejected_total: u64,
}

impl Default for PoolQuotaProbeReplenishCoordinator {
    fn default() -> Self {
        Self::new(POOL_QUOTA_PROBE_LOCAL_MAX_PROVIDERS)
    }
}

impl PoolQuotaProbeReplenishCoordinator {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            state: Mutex::new(PoolQuotaProbeReplenishState::default()),
        }
    }

    pub fn snapshot(&self) -> PoolQuotaProbeReplenishSnapshot {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        PoolQuotaProbeReplenishSnapshot {
            capacity: self.capacity,
            active: state.providers.len(),
            started_total: state.started_total,
            coalesced_total: state.coalesced_total,
            capacity_rejected_total: state.capacity_rejected_total,
        }
    }

    pub fn request(self: &Arc<Self>, provider_id: String) -> Option<PoolQuotaProbeReplenishGuard> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = state.providers.get_mut(&provider_id) {
            entry.pending = true;
            state.coalesced_total = state.coalesced_total.saturating_add(1);
            return None;
        }
        if state.providers.len() >= self.capacity {
            // Replenishment is best effort; the periodic base scan remains available.
            state.capacity_rejected_total = state.capacity_rejected_total.saturating_add(1);
            return None;
        }
        let identity = Arc::new(());
        state.providers.insert(
            provider_id.clone(),
            PoolQuotaProbeReplenishEntry {
                identity: Arc::clone(&identity),
                pending: true,
            },
        );
        state.started_total = state.started_total.saturating_add(1);
        Some(PoolQuotaProbeReplenishGuard {
            coordinator: Arc::clone(self),
            provider_id,
            identity,
            finished: false,
        })
    }

    pub fn spawn<F, Fut>(
        self: &Arc<Self>,
        provider_id: String,
        mut replenish: F,
    ) -> Option<tokio::task::JoinHandle<()>>
    where
        F: FnMut() -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        // Own the guard before spawn so cancellation before the first poll also cleans up.
        let mut guard = self.request(provider_id)?;
        Some(tokio::spawn(async move {
            while guard.next_pass() {
                replenish().await;
            }
        }))
    }
}

pub struct PoolQuotaProbeReplenishGuard {
    coordinator: Arc<PoolQuotaProbeReplenishCoordinator>,
    provider_id: String,
    identity: Arc<()>,
    finished: bool,
}

impl PoolQuotaProbeReplenishGuard {
    pub fn next_pass(&mut self) -> bool {
        let mut state = self
            .coordinator
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = state
            .providers
            .get_mut(&self.provider_id)
            .filter(|entry| Arc::ptr_eq(&entry.identity, &self.identity))
        {
            if entry.pending {
                entry.pending = false;
                return true;
            }
            // Check for a follow-up and release ownership in one critical section.
            state.providers.remove(&self.provider_id);
        }
        self.finished = true;
        false
    }
}

impl Drop for PoolQuotaProbeReplenishGuard {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let mut state = self
            .coordinator
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state
            .providers
            .get(&self.provider_id)
            .is_some_and(|entry| Arc::ptr_eq(&entry.identity, &self.identity))
        {
            state.providers.remove(&self.provider_id);
        }
    }
}
