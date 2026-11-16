//! OAuth quota probing and OAuth credential provisioning, below the gateway binary.
//!
//! `provisioning` turns a token payload into a stored catalog key: it builds the `auth_config`,
//! seals both envelopes, rotates the Codex credential generation and replaces a duplicate key
//! instead of creating a second one. `runtime` answers which endpoint a provider's OAuth and quota
//! work runs against, and refreshes one account's state after a write.
//!
//! One module per provider family (`antigravity`, `claude_code`, `codex`, `kiro`, `xai`) holds that
//! family's probe, over `shared`'s execution-plan builder and the quota-refresh persistence layer.
//! The probe builds an `ExecutionPlan` and hands it to the process, so it needs the plan's
//! ingredients, the execution runtime, and the catalog writes that record what it saw.

pub mod antigravity;
pub mod claude_code;
pub mod codex;
pub mod dispatch;
pub mod kiro;
mod pool_score;
pub mod provisioning;
pub mod runtime;
pub mod shared;
pub mod xai;

pub use self::pool_score::build_provider_key_pool_score_upsert;

use aether_data_contracts::repository::provider_catalog::ProviderCatalogKeyOAuthCredentialFence;

/// The credential a transport snapshot was read with, as a comparable value. A mirror of the app's
/// `ProviderTransportCredentialFence`: the ciphertext the request was planned against plus the
/// identity it must still match on write, so a stale refresh cannot land.
#[derive(Clone, PartialEq)]
pub struct ProviderOAuthCredentialFence {
    /// The ciphertext the request was planned against.
    pub encrypted_auth_config: String,
    /// The rest of the credential identity.
    pub credential: ProviderCatalogKeyOAuthCredentialFence,
}

/// Redacts the ciphertext, exactly as the app's `Debug` impl does.
///
/// The value is logged next to key ids on every fenced write; sealed or not, printing it
/// would put a copy of the credential envelope in the log stream of every quota refresh.
impl std::fmt::Debug for ProviderOAuthCredentialFence {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderOAuthCredentialFence")
            .field("encrypted_auth_config", &"[REDACTED]")
            .field("credential", &self.credential)
            .finish()
    }
}
