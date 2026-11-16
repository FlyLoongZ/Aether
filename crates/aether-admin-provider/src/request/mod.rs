//! The `request/` side of the provider family: the bodies the other families call and the
//! family's dispatchers.
//!
//! [`catalog`] holds the two key-state writes. [`builders`] the two endpoint record builders the
//! endpoint routes call. [`tasks`] the four pool batch bodies and the two automatic key cleanups.
//! [`oauth`] the three ephemeral stores and the Kiro IDC device calls, and [`oauth_store`] the
//! storage keys, purposes and TTLs those stores derive. [`routes`] the family dispatcher and the
//! two route-kind dispatchers.
//!
//! Every `impl AppState` here became a free function over the handle, so the first argument is
//! `state: &AdminAppState<'_, H>` and `GatewayError` is `ContractError`; a user-facing `String`
//! still crosses verbatim. The app keeps its `transport.rs` forwards and two entry points.

pub mod builders;
pub mod catalog;
pub mod oauth;
pub mod oauth_store;
pub mod routes;
pub mod tasks;
