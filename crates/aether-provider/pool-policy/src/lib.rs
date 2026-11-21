//! Pure provider-pool rules: quota, scheduling presets, admin projections,
//! redaction and status snapshots.
//!
//! These modules only read `serde_json` values and provider-catalog rows, so
//! they live outside the request-path crate and stay free of adapters, runtime
//! state and transport. The request-path crate (`aether-provider-pool`) depends
//! on this one for the shared rules and supplies its adapter facts at the call
//! site; this crate must never depend back on it.

pub mod pool;
pub mod presets;
pub mod quota;
pub mod redaction;
pub mod status;
