//! The key-pool configuration parser: a shim over
//! `aether_admin_provider::pool::config`.
//!
//! Every function here is pure over the stored `config.pool_advanced` JSON, so
//! the whole module moved. The glob keeps the two paths the rest of the app
//! spells — `handlers/admin/mod.rs` and `handlers/shared/provider_pool.rs` —
//! working unchanged.

pub(crate) use aether_admin_provider::pool::config::*;
