//! The app side of `aether-oauth`'s gateway ports.
//!
//! * [`gateway_ports`]: `AppState` as `OAuthStateKv`, `OAuthStateSecretSealer`,
//!   `OAuthProxyResolver` and the four identity-account capabilities.
//! * [`http_executor`]: `AppState` as `ExecutionRuntimeHost`, plus the `AdminAppState`-taking
//!   constructor of the executor wrapper.
//!
//! The port impls stay here; the mutation lock, the proxy resolver and the state store are
//! pure crate-side items, so call sites name `aether_oauth::gateway::*` directly.

mod gateway_ports;
mod http_executor;
pub(crate) use http_executor::GatewayOAuthHttpExecutor;
