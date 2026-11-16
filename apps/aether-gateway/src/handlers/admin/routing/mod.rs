//! The routing-profile family: a thin shim over [`aether_admin_routing`].
//!
//! [`host`] is `impl RoutingHost for AppState`, the single place that says this
//! process is the routing-profile host. The re-export keeps
//! `crate::handlers::admin::routing::maybe_build_local_admin_routing_response`
//! and its call site in `handlers/admin/routes.rs`.
//!
//! The family has no tests here: its routes are exercised end to end by the app's
//! control and front-door suites, which drive a real `AppState`. Those must not
//! move below the binary, because they test this process's data layer, not the
//! family's dispatch.

mod host;

pub(crate) use aether_admin_routing::maybe_build_local_admin_routing_response;
