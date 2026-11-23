//! The provider summary views: `/api/admin/providers`, `/summary`,
//! `/providers/{id}/summary` and `/providers/{id}/health-monitor`.
//!
//! Every one is a read-only projection of rows the host hands over: four readers plus one pure
//! value builder ([`value`]). The readers stay separate because the three list-shaped views load
//! different subsets (endpoints and key counts, keys and model stats, candidates), and one shared
//! loader would read rows no view renders.
//!
//! Most reads are straight [`AdminHostCore`](aether_admin_api::AdminHostCore) forwards, since the
//! app's methods were one-line forwards. Three
//! stay on [`ProviderHost`](crate::host::ProviderHost): `list_provider_catalog_providers` and
//! `list_provider_catalog_endpoints_by_provider_ids` open credential envelopes, and
//! `read_provider_quota_snapshot` reads through the process's quota cache.

pub mod aggregates;
pub mod health;
pub mod list;
pub mod value;

pub use self::aggregates::{
    build_admin_provider_summary_payload, build_admin_providers_summary_payload,
};
pub use self::health::build_admin_provider_health_monitor_payload;
pub use self::list::build_admin_providers_payload;
