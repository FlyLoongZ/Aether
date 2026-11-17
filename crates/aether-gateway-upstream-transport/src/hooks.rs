//! Narrow injection points for facts only the gateway app can know.
//!
//! The upstream-target admission budget and the frontdoor self-loop guard live in
//! app-owned state. Both are installed once and read on every use, so a value
//! published after startup still takes effect, and nothing here caches a result.
//! ```ignore
//! // gateway app, once at startup
//! aether_gateway_upstream_transport::install_upstream_target_gate_limit_source(|| {
//!     crate::state::upstream_target_gate_limit_from_env()
//!         .unwrap_or_else(crate::state::upstream_target_gate_auto_limit)
//! });
//! ```

use std::sync::OnceLock;

/// Returns the upstream-target admission budget the app would use.
///
/// Returning `0` means "unknown": the transport then falls back to
/// [`DEFAULT_UPSTREAM_TARGET_GATE_LIMIT`].
type UpstreamTargetGateLimitSource = fn() -> usize;

/// Returns `Some(detail)` when `url` resolves back to the local gateway
/// frontdoor.
type FrontdoorSelfLoopDetector = fn(&str) -> Option<String>;

/// Admission budget used to size direct `reqwest` client shards when no source is
/// installed, or when the installed source reports `0` ("unknown"). Mirrors the
/// gateway's auto-limit floor in `state::app`, so shard sizing stays usable
/// instead of collapsing to a single client per origin.
pub const DEFAULT_UPSTREAM_TARGET_GATE_LIMIT: usize = 10_000;

static UPSTREAM_TARGET_GATE_LIMIT_SOURCE: OnceLock<UpstreamTargetGateLimitSource> = OnceLock::new();
static FRONTDOOR_SELF_LOOP_DETECTOR: OnceLock<FrontdoorSelfLoopDetector> = OnceLock::new();

static FRONTDOOR_APP_PORT: OnceLock<u16> = OnceLock::new();

/// Records the port the front door listens on.
///
/// The binary parses it at start-up and the detector installed above already
/// knows it, but tests build URLs from it, and a URL is a string.
pub fn install_frontdoor_app_port(app_port: u16) {
    let _ = FRONTDOOR_APP_PORT.set(app_port);
}

pub fn frontdoor_app_port() -> Option<u16> {
    FRONTDOOR_APP_PORT.get().copied()
}

/// Installs the app's upstream-target admission budget source.
///
/// Repeated calls are ignored; the first installed source wins for the life of
/// the process.
pub fn install_upstream_target_gate_limit_source(source: fn() -> usize) {
    let _ = UPSTREAM_TARGET_GATE_LIMIT_SOURCE.set(source);
}

/// Installs the app's frontdoor self-loop detector.
/// Repeated calls are ignored; the first installed detector wins for the life of
/// the process. The detector must re-read any runtime state it needs, since the
/// frontdoor port is configured after startup.
pub fn install_frontdoor_self_loop_detector(detector: fn(&str) -> Option<String>) {
    let _ = FRONTDOOR_SELF_LOOP_DETECTOR.set(detector);
}

/// Upstream-target admission budget used for direct client shard sizing.
pub(crate) fn upstream_target_gate_limit() -> usize {
    match UPSTREAM_TARGET_GATE_LIMIT_SOURCE
        .get()
        .map(|source| source())
    {
        Some(limit) if limit > 0 => limit,
        _ => DEFAULT_UPSTREAM_TARGET_GATE_LIMIT,
    }
}

/// `Some(detail)` when `url` resolves back to the local gateway frontdoor.
///
/// The detector is consulted on every call, never cached.
pub(crate) fn frontdoor_self_loop_guard_error(url: &str) -> Option<String> {
    FRONTDOOR_SELF_LOOP_DETECTOR
        .get()
        .and_then(|detector| detector(url))
}
