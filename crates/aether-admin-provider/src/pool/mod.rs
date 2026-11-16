//! The provider key pool: configuration parsing and the runtime counters.
//!
//! Two halves, both below the admin tree today because the request path reads
//! them too:
//!
//! * [`config`] turns one provider's `config.pool_advanced` JSON into
//!   [`AdminProviderPoolConfig`](aether_provider_pool::config::AdminProviderPoolConfig).
//!   Pure: no host, no runtime, no I/O.
//! * [`runtime`] owns the Redis-shaped keys the pool scheduler keeps —
//!   sticky sessions, cooldowns, cost windows, latency samples, LRU scores,
//!   stream-timeout counters — and the admin-facing reads and mutations over
//!   them.
//!
//! Nothing here reaches the data layer. The only host state is the
//! [`RuntimeState`](aether_runtime_state::RuntimeState) handle it is handed, so
//! the runtime modules take `&RuntimeState` directly and stay usable from the
//! request path, the maintenance workers and the admin handlers alike.

pub mod config;
pub mod runtime;
