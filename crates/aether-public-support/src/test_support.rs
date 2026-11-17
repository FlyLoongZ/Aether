//! Loopback listeners for the one test that needs a real socket.
//!
//! The redirect test in `test_connection/route.rs` stands two in-process servers up; the
//! retrying bind it needs is `aether_test_support::bind_loopback_listener`, reached through
//! this module so the call site stays `crate::test_support::bind_loopback_listener`.

pub(crate) use aether_test_support::bind_loopback_listener;
