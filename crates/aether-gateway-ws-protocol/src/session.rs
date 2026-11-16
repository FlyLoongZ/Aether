//! Connection-scoped limits shared by every AI WebSocket lane.
//!
//! One socket must not be able to retain gateway resources indefinitely, so the
//! frame ceilings, the initial-message timeout and the write deadlines are the
//! same constants in every lane. They live here rather than next to any one
//! session loop because a lane that drifted from them would be a silent
//! resource-exhaustion hole, not a bug in that lane.

//! Connection-scoped limits and primitives shared by AI WebSocket sessions.

use std::time::{Duration, Instant};

/// The public Responses WebSocket contract is intentionally bounded so a
/// single active socket cannot retain gateway resources indefinitely.
#[derive(Debug, Clone, Copy)]
pub struct WebSocketSessionLimits {
    pub max_frame_size: usize,
    pub max_message_size: usize,
    pub initial_message_timeout: Duration,
    pub max_connection_duration: Duration,
}

pub const RESPONSES_WEBSOCKET_SESSION_LIMITS: WebSocketSessionLimits = WebSocketSessionLimits {
    max_frame_size: 16 << 20,
    max_message_size: 16 << 20,
    initial_message_timeout: Duration::from_secs(60),
    max_connection_duration: Duration::from_secs(60 * 60),
};

pub const LIVE_WEBSOCKET_SESSION_LIMITS: WebSocketSessionLimits = WebSocketSessionLimits {
    max_frame_size: 16 << 20,
    max_message_size: 16 << 20,
    initial_message_timeout: Duration::from_secs(60),
    max_connection_duration: Duration::from_secs(60 * 60),
};

pub const REALTIME_WEBSOCKET_SESSION_LIMITS: WebSocketSessionLimits = WebSocketSessionLimits {
    max_frame_size: 16 << 20,
    max_message_size: 16 << 20,
    initial_message_timeout: Duration::from_secs(60),
    max_connection_duration: Duration::from_secs(60 * 60),
};

/// A peer that stops draining its receive window must not be able to pin the
/// relay loop.  Session loops await socket writes inside a `tokio::select!`,
/// so an unbounded write also suspends the connection and per-turn deadlines
/// that would otherwise reclaim the upstream socket and the shared upstream
/// admission permits.
pub const RELAY_WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// Frames the gateway emits while tearing a session down are best-effort: the
/// session is ending either way, so an unresponsive peer must not delay
/// releasing the upstream.
pub const TEARDOWN_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

pub const CLOSE_POLICY_VIOLATION: u16 = 1008;
pub const CLOSE_INTERNAL_ERROR: u16 = 1011;
pub const CLOSE_TRY_AGAIN: u16 = 1013;
pub const WEBSOCKET_LOG_TRANSPORT: &str = "websocket";

/// Waits for an optional per-turn deadline without allocating a timer when no
/// turn is active.  The protocol adapter retains ownership of the deadline's
/// meaning and terminal outcome.
pub async fn wait_for_optional_deadline(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await,
        None => std::future::pending::<()>().await,
    }
}
