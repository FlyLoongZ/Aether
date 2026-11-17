//! Provider-key pool-score rows, re-exported from the shared builder.
//!
//! The builder is not declared here. It lives in
//! `aether_gateway_handler_support::pool_scores`, because the admin write paths
//! (key creation, OAuth provisioning, the maintenance rebuild) need it too and
//! cannot reach into the planner. Two copies of the same ~40-field row would
//! drift the first time either side gained a field, and the row's id is read back
//! by `read_admin_pool_scores_by_key_id`, so a drifted copy is a silent
//! scheduling bug rather than a compile error.
//!
//! Re-exporting (rather than declaring) keeps the module path its callers spell —
//! `aether_ai_planner::pool_scores::…`, used by `aether-gateway-maintenance-core`,
//! `aether-admin-system-transfer` and the gateway's import tests — resolving. This
//! is not a new dependency edge: the planner already depends on
//! `aether-gateway-handler-support` for `catalog::provider_key_status_snapshot_payload`
//! and `catalog::provider_key_health_summary`, and handler-support does not depend
//! on the planner, so the direction stays acyclic.
//!
//! `provider_key_pool_score_id` / `provider_key_pool_score_scope` stay re-exported
//! from `aether_pool_core`, which owns the hash the pool readers look rows up by.

pub use aether_gateway_handler_support::pool_scores::build_provider_key_pool_score_upsert;
pub use aether_pool_core::{provider_key_pool_score_id, provider_key_pool_score_scope};
