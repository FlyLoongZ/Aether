//! Pure AI request-planning layer of the Aether gateway.
//!
//! The invariant for anything that lives here: it must not mention `AppState` (or
//! `PlannerAppState`), because it must be usable without a gateway host; it must not mention
//! `GatewayError`, because it does not own the gateway's error vocabulary; and it must reach
//! other modules only through the standalone crates (`aether_ai_formats`, `aether_ai_serving`,
//! `aether_provider_transport`, `aether_scheduler_core`, `aether_gateway_orchestration`,
//! `aether_gateway_handler_support`, `aether_http`) or through its siblings in this crate.
//!
//! The gateway keeps a `pub(crate) use` shim for every symbol it used to reach through
//! `crate::ai_serving::planner::…`. This crate does not depend on the gateway and must never
//! start to. Do not add IO, logging, `async fn`, or anything that needs the process here.

pub mod common;
pub mod passthrough;
pub mod plan_builders;
pub mod pool_scores;
pub mod report_context;
pub mod request_gzip;
pub mod route;
pub mod spec_metadata;
pub mod standard;
