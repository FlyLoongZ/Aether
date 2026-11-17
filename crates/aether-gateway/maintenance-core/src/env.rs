//! Environment knobs shared by the maintenance workers.
//!
//! Each worker's `from_env` clamps its own numbers; only the "read a string and
//! parse it, fall back on anything unexpected" part is common, and it had grown
//! a copy per worker.

/// Read a `u64` env var, falling back on any unreadable or unparseable value.
pub fn env_u64(name: &str, default_value: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(default_value)
}

/// The same for a `usize` knob.
pub fn env_usize(name: &str, default_value: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(default_value)
}
