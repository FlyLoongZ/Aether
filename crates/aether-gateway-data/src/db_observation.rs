//! Per-request database timing observation.
//!
//! The data layer owns the *measurement*; the gateway owns the *sink*. Splitting
//! it this way keeps the trait object-safe (a single generic `observe` method
//! would not be), and lets the data layer run without any request context.

use std::future::Future;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use aether_data::DatabasePoolSummary;

/// Sink for database pool snapshots and per-operation timings.
///
/// Implemented by the gateway over its request-scoped task local. Every method
/// is non-generic so the trait stays `dyn`-compatible.
pub trait DbOperationObserver: Send + Sync {
    /// Records a pool snapshot for the current request, if there is one.
    fn record_pool_summary(&self, pool: DatabasePoolSummary);
    /// Records how long one database operation took.
    fn record_timing_ms(&self, operation: &'static str, elapsed_ms: u64);
}

/// Observer for contexts with no request diagnostics: discards everything.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopDbOperationObserver;

impl DbOperationObserver for NoopDbOperationObserver {
    fn record_pool_summary(&self, _pool: DatabasePoolSummary) {}
    fn record_timing_ms(&self, _operation: &'static str, _elapsed_ms: u64) {}
}

/// Process-wide observer, installed once at startup.
///
/// A global is the honest shape here: the sink is the same for every request and
/// must be reachable from data-layer code that has no `self` to carry it.
static DB_OPERATION_OBSERVER: OnceLock<Arc<dyn DbOperationObserver>> = OnceLock::new();

/// Installs the process-wide observer. Idempotent: only the first call wins.
pub fn install_db_operation_observer(observer: Arc<dyn DbOperationObserver>) {
    let _ = DB_OPERATION_OBSERVER.set(observer);
}

/// Records the pool snapshot (if any), runs `future`, then records its duration.
///
/// Falls back to running the future untouched when no observer is installed, so
/// the data layer keeps working in tests and background workers.
pub async fn observe_db_operation<F, T>(
    operation: &'static str,
    pool: Option<DatabasePoolSummary>,
    future: F,
) -> T
where
    F: Future<Output = T> + Send,
    T: Send,
{
    let observer = DB_OPERATION_OBSERVER.get();
    if let (Some(observer), Some(pool)) = (observer, pool) {
        observer.record_pool_summary(pool);
    }
    let started_at = Instant::now();
    let output = future.await;
    if let Some(observer) = observer {
        observer.record_timing_ms(operation, started_at.elapsed().as_millis() as u64);
    }
    output
}
