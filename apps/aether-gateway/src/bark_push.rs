//! Bark push — the implementation now lives in `aether-notification::bark`.
//!
//! The only gateway-side consumer is the admin module status page, which asks
//! whether Bark is configured. The sender and its config reader are used by the
//! important-notification dispatcher inside the crate, so they are not
//! re-exported here.
