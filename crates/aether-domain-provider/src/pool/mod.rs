//! The provider key pool: configuration parsing and the runtime counters.
//!
//! [`config`] turns one provider's `config.pool_advanced` JSON into
//! [`AdminProviderPoolConfig`](aether_provider_pool::config::AdminProviderPoolConfig); it is
//! pure, with no host, runtime or I/O. [`runtime`] owns the runtime-shaped keys the pool
//! scheduler keeps (sticky sessions, cooldowns, cost windows, latency samples, LRU scores,
//! stream-timeout counters) and the admin-facing reads and mutations over them.
//!
//! Nothing here reaches the data layer. The only host state is the
//! [`RuntimeState`](aether_runtime_state::RuntimeState) handle it is handed, so the runtime
//! modules take `&RuntimeState` directly and stay usable from the request path, the maintenance
//! workers and the admin handlers alike.

// `config` was this crate's own `pool_advanced` parser. It now lives in
// `aether-provider-pool` next to the types it produces, so the gateway's request
// path can parse a provider's pool config without reaching into the admin tree.
// The name stays as a re-export: thirteen call sites in this crate import through
// `crate::pool::config::…`.
pub use aether_provider_pool::config;
pub mod runtime;
