//! Retrying loopback bind for tests that stand up a local upstream server.
//!
//! The bind lives in `aether_test_support`, which a `#[cfg(test)]` module can reach across the
//! crate boundary; this module keeps the path the stream-pump and websocket tests already use
//! (`crate::test_support::bind_loopback_listener`).

pub(crate) use aether_test_support::bind_loopback_listener;
