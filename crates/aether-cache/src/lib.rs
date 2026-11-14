//! Shared in-memory cache primitives.
//!
//! - [`OnceMap`]: keyed cache with request coalescing and invalidation.
//! - [`Gate`]: "at most once per window, per key".
//! - [`Snapshot`]: one whole-table version, replaced as a unit.
//!
//! None substitutes for another.
//!
//! [`CacheWeight`] is the only input to a cache's byte budget: values say how large they are,
//! so capacity is expressed in bytes rather than in a guessed number of entries. Caches can
//! share one [`CacheBudget`], a process-wide ledger of what the layer retains that admits or
//! refuses but never reclaims for another cache. Windows are per call, never per cache, and
//! caches charge what they retain, keys and per-entry bookkeeping included, so `capacity_bytes`
//! bounds memory rather than the size of values alone.

mod budget;
mod gate;
mod housekeeper;
mod namespace;
mod once_map;
mod snapshot;

pub use aether_contracts::cache_weight::{
    optional_strings_weight, value_weight, vec_weight, CacheWeight,
};
pub use budget::CacheBudget;
pub use gate::Gate;
pub use housekeeper::start_housekeeper;
pub use namespace::CacheKeyNamespace;
pub use once_map::{Admission, CacheObserver, OnceMap, OnceMapBuilder, OnceMapError, PublishedMap};
pub use snapshot::Snapshot;
