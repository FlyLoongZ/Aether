//! The per-provider Provider Ops operations.
//!
//! [`support`] holds the request bodies and the two "Rust execution runtime only" messages.
//! [`config`] reads the stored `config.provider_ops` object, merges credentials into it,
//! migrates a one-generation-old envelope and saves or deletes it with compare-and-swap.
//! [`verify`] and [`actions`] build an `ExecutionPlan` from a stored connector plus
//! credentials and hand it to `execute_execution_runtime_sync_plan`. [`routes`] is the
//! `route_kind` dispatch.
//!
//! [`balance_cache`] is the one state that is neither the data layer nor the pool runtime: a
//! per-provider runtime-KV cache of the last balance payload, plus the single-flight guard
//! that keeps the console's auto-refresh from stampeding the upstream.

pub mod actions;
mod balance_cache;
mod config;
mod routes;
mod support;
mod verify;

pub use self::balance_cache::store_admin_provider_ops_balance_cache;
pub use self::config::admin_provider_ops_credential_snapshot;
pub(crate) use self::routes::maybe_build_local_admin_provider_ops_providers_response;
