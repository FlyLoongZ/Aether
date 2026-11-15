//! Clock readers used by request scheduling and measurement paths.
//!
//! The readers themselves live in `aether_contracts::unix_time` so that every
//! crate reads the clock the same way; this module only re-exports them under
//! the path the gateway has always used (`crate::clock::…`), so no call site
//! has to change. What stays here is `request_distribution_seed`, which owns a
//! process-global counter and a rotation scheme that are gateway policy rather
//! than a clock reading.

use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) use aether_contracts::unix_time::{
    current_unix_ms, current_unix_secs, instant_from_unix_secs,
};

static REQUEST_DISTRIBUTION_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn request_distribution_seed() -> u64 {
    let now_ms = current_unix_ms();
    let counter = REQUEST_DISTRIBUTION_COUNTER.fetch_add(1, Ordering::Relaxed);
    now_ms.rotate_left(21) ^ counter
}
