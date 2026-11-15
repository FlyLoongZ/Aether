use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static REQUEST_DISTRIBUTION_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// 注入型 `now` 是整秒（`u64`），而库里的瞬时列是 `timestamptz`。
///
/// 这个函数存在的意义是「把**同一个** `now_unix_secs` 折算成瞬时」，
/// 而不是另取一次 `Utc::now()`：窗口边界是用同一个 `now_unix_secs` 算出来的，
/// 记录的时间若来自另一次读数，就可能落在自己所属的窗口之外。
pub(crate) fn instant_from_unix_secs(unix_secs: u64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(i64::try_from(unix_secs).unwrap_or(i64::MAX), 0)
        .unwrap_or(chrono::DateTime::<chrono::Utc>::MAX_UTC)
}

pub(crate) fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn request_distribution_seed() -> u64 {
    let now_ms = current_unix_ms();
    let counter = REQUEST_DISTRIBUTION_COUNTER.fetch_add(1, Ordering::Relaxed);
    now_ms.rotate_left(21) ^ counter
}
