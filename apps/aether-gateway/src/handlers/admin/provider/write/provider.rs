//! The provider record builders: a shim over `aether_admin_provider::write::provider`.
//!
//! Five names, all spelled by modules this wave may not edit:
//!
//! * `handlers/admin/request/provider/builders.rs` — the two `AppState`
//!   forwarders for the create/update routes, plus
//!   `apply_admin_fixed_provider_endpoint_template_overrides` on the manual
//!   endpoint-edit path;
//! * `handlers/admin/provider/endpoint_keys/quota.rs`,
//!   `handlers/admin/provider/oauth/runtime.rs` and
//!   `maintenance/runtime/fixed_provider_reconciliation.rs` — the reconciler,
//!   called after a provider row or its OAuth state changed;
//! * `handlers/admin/mod.rs` and `admin_api.rs` — the same reconciler, re-exported
//!   up to the request lifecycle and the fixed-provider maintenance worker.
//!
//! The module file (rather than a directory) is kept on purpose: the reconciler's
//! override ledger and the endpoint builders it diffs against are one unit, and
//! wave 4b–5 call sites are written against this path.

pub(crate) use aether_admin_provider::write::provider::{
    reconcile_admin_fixed_provider_template_endpoints,
    reconcile_admin_fixed_provider_template_endpoints_after_update,
};
