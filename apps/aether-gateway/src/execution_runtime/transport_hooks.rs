//! Installs the injection points the direct upstream transport needs.
//!
//! `aether-gateway-upstream-transport` must not depend on the gateway app, but two values
//! it uses are derived from app-owned policy: the upstream-target admission budget, which
//! sizes the direct `reqwest` client shard cache, and the frontdoor self-loop guard, which
//! needs the runtime frontdoor port.
//!
//! The self-loop guard is installed by `frontdoor_loop_guard::set_gateway_frontdoor_app_port`,
//! in the same file that sets the port so the two cannot drift. The gate-limit source is
//! installed here from the three execution entry points.
//!
//! Installs are idempotent (`OnceLock`) and the closures are re-evaluated per request, so
//! calling this on every request is cheap.

/// Installs the transport hooks that are not owned by another app module.
pub(crate) fn ensure_transport_hooks() {
    aether_gateway_upstream_transport::install_upstream_target_gate_limit_source(|| {
        crate::state::upstream_target_gate_limit_from_env()
            .unwrap_or_else(crate::state::upstream_target_gate_auto_limit)
    });
}
