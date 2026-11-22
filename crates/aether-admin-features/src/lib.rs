//! The admin feature family, below the gateway binary.
//!
//! Two admin surfaces that have nothing to do with users, providers or bills: the
//! Gemini file-mapping ledger (`/api/admin/gemini-files/**`) and the
//! background-task console (`/api/admin/tasks/**`), which share the `features`
//! dispatcher slot.
//!
//! Most of what looked like host ports are leaves: the transport helpers are pure functions in
//! `aether-provider-transport`, and repository reads and writes are the named data-layer
//! forwards on [`AdminHostCore`](aether_admin_api::AdminHostCore).
//! [`FeaturesHost`] keeps only what the process alone can answer, and entry points take
//! `&AdminAppState<'_, H>` with `H: FeaturesHost + ?Sized`.

#![recursion_limit = "256"]

pub mod background_tasks;
pub mod gemini_files;
pub mod host;
mod mapping;
mod paths;
mod pure;
mod routes;

pub use self::host::{data_layer_error, FeaturesHost};
pub use self::routes::maybe_build_local_admin_features_response;
