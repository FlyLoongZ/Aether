//! Pure admin rules for provider pools, redaction and status snapshots.
//!
//! These modules only read `serde_json` values and provider-catalog rows, so
//! they live outside the request-path crate. The hot-path crate must not grow a
//! dependency back on this one; admin-facing callers depend on it directly.

pub mod pool;
pub mod redaction;
pub mod status;
