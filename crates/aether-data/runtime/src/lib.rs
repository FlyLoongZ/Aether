//! Runtime data access for Aether.
//!
//! This crate is the runtime data-access composition layer. It builds the
//! PostgreSQL backend, owns maintenance/backfill workflows, and exposes
//! application-facing backend handles. Shared repository contracts live in
//! `aether-data-contracts`; request-path SQL and executable migrations live in
//! the adapter crates, and test-only in-memory repositories live in
//! `aether-data-memory`.
//!
//! See `crates/aether-data/runtime/README.md` for the layer map.

pub mod backend;
mod config;
mod error;
pub mod lifecycle;
pub mod maintenance;
pub mod maintenance_metrics;

pub use aether_data_contracts::PostgresPoolConfig;
pub use backend::PostgresBackend;
pub use backend::{
    DataBackends, DataReadRepositories, DataTransactionBackends, DataWriteRepositories,
    StoredSecretCiphertext, SECRET_SCAN_TARGETS,
};
pub use config::DataLayerConfig;
pub use error::DataLayerError;
pub use maintenance::{
    DatabaseMaintenanceSummary, DatabasePoolSummary, DatabasePostgresActivityGroup,
    DatabasePostgresObservabilitySnapshot, StatsDailyAggregationInput,
    StatsDailyAggregationSummary, StatsHourlyAggregationInput, StatsHourlyAggregationSummary,
    WalletDailyUsageAggregationInput, WalletDailyUsageAggregationResult,
};
pub use maintenance_metrics::{
    postgres_activity_group_metric_samples, postgres_activity_group_unavailable_metric_samples,
    postgres_observability_metric_samples, postgres_observability_unavailable_metric_samples,
};
