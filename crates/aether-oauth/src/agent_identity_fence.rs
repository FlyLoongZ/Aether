//! The two types the retry path borrows from the OAuth refresh machinery.
//!
//! They lived in `state/oauth.rs`, which made `execution_runtime` import `state`
//! — one direction of a real cycle. Nothing in them reads a host.

/// Whether a Codex agent-identity key's stored auth config still matches the
/// generation the runtime observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentIdentityAuthConfigFence {
    NotAgentIdentity,
    Current,
    StaleGeneration,
}

/// What the request knows about the credential generation it started with.
///
/// Borrowed rather than owned: it is built on the retry path and lives for the
/// length of one refresh attempt.
#[derive(Debug, Clone, Copy)]
pub struct CodexRuntimeOAuthObservation<'a> {
    pub request_started_at_unix_ms: u64,
    pub request_order_id: &'a str,
    pub observed_credential_generation: Option<&'a str>,
    pub runtime_invalid_reason: Option<&'a str>,
}
