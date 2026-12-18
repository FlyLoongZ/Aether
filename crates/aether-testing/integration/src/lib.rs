//! Shared support library for the integration scenarios.
//!
//! Scenario binaries live under `tests/` (and the explicit multi-file targets
//! in `Cargo.toml`); `src/bin` keeps the opt-in pressure tools out of ordinary
//! test-support builds. The `support` modules are ordinary library modules so
//! every scenario imports them as `aether_integration_tests::support::...`.

pub mod support;
