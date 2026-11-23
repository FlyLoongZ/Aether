//! What the provider OAuth surface needs from the process it runs in.
//!
//! A second trait, not more [`ProviderHost`] methods, because the dispatch layer needs two
//! leaf traits on top: [`ExecutionRuntimeHost`], whose `GatewayOAuthHttpExecutor` every token
//! request runs through, and [`BackgroundTaskJournal`], which the batch and cookie workers
//! write their run rows through. As supertraits they let every `oauth/dispatch` function
//! take one bound (`H: ProviderOAuthHost`), with `Clone + 'static` for the spawned workers.
//!
//! Everything reachable through the [`AdminHostCore`](aether_admin_api::AdminHostCore)
//! data-layer forwards or [`AdminHostCore::runtime`](aether_admin_api::AdminHostCore::runtime)
//! is called there. What remains is sealed state, stored under a purpose-derived key with the
//! process key ring: the OAuth transport, the Kiro OIDC calls, the proxy resolver, the
//! refresh lease pipeline and the fenced credential CAS.
use crate::host::ProviderHost;
use aether_oauth::gateway::ExecutionRuntimeHost;
use aether_task_runtime::journal::BackgroundTaskJournal;

/// The host a provider OAuth route runs in. A blanket impl, so the app never writes an `impl
/// ProviderOAuthHost` block: `AppState` satisfies all three parts, and one sealed composition
/// replaces three bounds on every signature.
pub trait ProviderOAuthHost:
    ProviderHost + ExecutionRuntimeHost + BackgroundTaskJournal + Clone + 'static
{
}

impl<T> ProviderOAuthHost for T where
    T: ProviderHost + ExecutionRuntimeHost + BackgroundTaskJournal + Clone + 'static
{
}

// The methods themselves stay on `ProviderHost`: a second 28-method trait would
// be a second thing every host answers for one family. This file exists for the
// three leaf supertraits and their argument.
