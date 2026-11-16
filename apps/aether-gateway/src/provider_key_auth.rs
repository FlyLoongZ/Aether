//! Shim for the provider-key auth model.
//!
//! [`ProviderKeyCredentialKind`], [`ProviderKeyRuntimeAuthKind`] and the
//! `provider_key_*` predicates moved to `aether-gateway-handler-support` when the
//! catalog projection did: the projection is the heaviest reader, the admin
//! pool/oauth/write paths are the others, and all of them now sit above the same
//! crate. This module exists only so `crate::provider_key_auth::…` call sites keep
//! their name — the same precedent as `crate::headers` and
//! `crate::control::management_token_permissions`.

pub(crate) use aether_gateway_handler_support::provider_key_auth::*;
