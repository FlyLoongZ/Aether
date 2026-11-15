//! Whether a request aborts when its client disconnects.
//!
//! The answer belongs to the request, not to a caller: routing resolves a group's
//! [`RoutingExecutionPolicy`] once per request, and the execution layer later asks
//! [`cancel_on_client_disconnect`] without receiving the policy. A task local is the
//! smallest thing that binds the answer to the request, so the declaration, the producer
//! (routing) and the consumer (execution) all live here.
//!
//! Outside a scope both directions are inert: [`configure_client_disconnect`] drops the
//! write and [`cancel_on_client_disconnect`] answers `false`, so a caller that never
//! entered the request lifecycle still gets a usable answer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::RoutingExecutionPolicy;

tokio::task_local! {
    /// The request-scoped "cancel when the client disconnects" decision.
    ///
    /// The request lifecycle seeds it before the handler runs, so a request that
    /// fails before routing resolves a policy keeps the conservative default.
    /// Routing then overwrites it from the resolved policy.
    pub static CANCEL_ON_CLIENT_DISCONNECT: Arc<AtomicBool>;
}

/// Publish a resolved policy's disconnect behaviour to the current request.
///
/// A no-op outside a request scope. `Release`/`Acquire` order the write against
/// the lifecycle's read on the other side of the request future, which may be
/// polled on another worker thread.
pub fn configure_client_disconnect(policy: RoutingExecutionPolicy) {
    let _ = CANCEL_ON_CLIENT_DISCONNECT.try_with(|cancel| {
        cancel.store(policy.cancel_on_client_disconnect, Ordering::Release);
    });
}

/// Whether the current request asks to be cancelled when its client disconnects.
///
/// `false` outside a request scope, where no policy was ever resolved.
pub fn cancel_on_client_disconnect() -> bool {
    CANCEL_ON_CLIENT_DISCONNECT
        .try_with(|cancel| cancel.load(Ordering::Acquire))
        .unwrap_or(false)
}
