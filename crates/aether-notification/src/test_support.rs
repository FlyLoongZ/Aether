//! Loopback listeners for tests that need a real socket.
//!
//! The retrying bind is `aether_test_support::bind_loopback_listener`; this module only keeps
//! the path the crate's tests already call (`crate::test_support::bind_loopback_listener`).
//! Everything else those tests need they build themselves.

pub(crate) use aether_test_support::bind_loopback_listener;
