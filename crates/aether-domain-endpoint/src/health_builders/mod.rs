//! The six payload builders behind `/api/admin/endpoints/{health,rpm}/**`.
//!
//! [`keys`] handles one key at a time: its health snapshot, its RPM counter and
//! the two recovery forms, each a `read_provider_catalog_keys_by_ids` followed by
//! a projection of `health_by_format` / `circuit_breaker_by_format`. [`status`]
//! folds the whole catalogue per api format: providers → endpoints → key summaries.
//!
//! These are functions of `H: EndpointHost` plus values, so they are crate functions rather
//! than trait methods; the trait keeps only what needs the process. Every data-layer read is
//! flattened to `Option`, because a layer that is not configured and one that failed are one
//! answer, so this crate has no `DataLayerError → ContractError` conversion point.

mod keys;
mod status;

pub use self::keys::{
    build_admin_key_health_payload, build_admin_key_rpm_payload, recover_admin_key_health,
    recover_all_admin_key_health,
};
pub use self::status::build_admin_endpoint_health_status_payload;
pub use self::status::build_admin_health_summary_payload;
