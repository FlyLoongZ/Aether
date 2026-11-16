//! The bundle an admin route dispatcher hands a family entry point.
//!
//! This is the crate's [`aether_admin_api::AdminRouteRequest`], pinned to this
//! process's host: `AdminRouteRequest<'a, AppState>`. It embeds the crate's
//! `AdminAppState`, so `request.state()` yields the same handle every other
//! admin module spells `AdminAppState<'_>`, and the `Deref` that handle carries
//! reaches the host methods the 21 admin route families call.

/// The admin route bundle, pinned to this process.
pub(crate) use crate::admin_api::AdminRouteRequest;
