//! Where the provider-key pool-score builder lives.
//!
//! `provisioning` seeds a pool score for every catalog key it writes, so a freshly authorized
//! account is schedulable immediately instead of waiting for the next maintenance pass. The
//! builder itself is `aether_gateway_handler_support::pool_scores`'s: it reads the key's
//! health/quota projection and the existing score row and leaves the ranking to
//! `aether_pool_core`, so it needs no host and this crate does not restate it.
//!
//! It is re-exported here because [`super`] is the spelling the rest of this crate uses.

pub use aether_gateway_handler_support::pool_scores::build_provider_key_pool_score_upsert;
