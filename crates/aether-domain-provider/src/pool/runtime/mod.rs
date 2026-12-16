//! The provider key pool's runtime counters, as the request path and the admin routes
//! read and write them.
//!
//! Every module here is reachable from three callers with nothing else in common: the request
//! path's `dispatch/pool_scheduler.rs`, the maintenance workers, and the admin pool routes. The
//! counters are process state, not data-layer or admin state, so the functions take
//! [`RuntimeState`](aether_runtime_state::RuntimeState) directly, and the crate needs no host
//! method for them.
//!
//! `reads` and `writes` are `pub` because the gateway's request path calls them, `mutations`
//! because `crud::pool` does; `keys` (the runtime key shapes) and `leases` are the vocabulary
//! they share.

pub mod keys;
pub mod leases;
pub mod mutations;
pub mod reads;
pub mod status;
pub mod writes;

pub use self::leases::release_admin_provider_pool_key_lease;
pub use self::mutations::{clear_admin_provider_pool_cooldown, reset_admin_provider_pool_cost};
pub use self::reads::{
    read_admin_provider_pool_cooldown_counts, read_admin_provider_pool_key_cooldown_reason,
    read_admin_provider_pool_runtime_state, read_provider_pool_scheduling_runtime_state,
    read_provider_pool_sticky_bound_key_id,
};
pub use self::status::build_admin_provider_pool_status_payload;
pub use self::writes::{
    admin_provider_pool_key_terminal_error_reason, record_admin_provider_pool_error,
    record_admin_provider_pool_stream_timeout, record_admin_provider_pool_success,
};
