//! The provider key-pool runtime: a shim over
//! `aether_admin_provider::pool::runtime`.
//!
//! Every item takes a `RuntimeState` (or, for the two mutations, the host
//! handle) and nothing else, so the whole module moved. The glob re-export keeps
//! the paths the rest of the app already spells: the request path's scheduling
//! reads, the write-side feedback and key-lease release, the admin read routes,
//! and the pool-status view with its two maintenance mutations.

pub(crate) use aether_admin_provider::pool::runtime::*;
