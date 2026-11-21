//! Request-path facade over the pure quota rules.
//!
//! The quota window math, the account-exhaustion decisions and the
//! provider-specific bucket predicates live in `aether-provider-pool-policy`,
//! because the admin projections read exactly the same catalog rows. This
//! module re-exports them for the adapters and keeps the one lookup that needs
//! the adapter registry: which provider type owns a quota metadata update.

pub use aether_provider_pool_policy::quota::*;

use serde_json::Value;

use crate::service::ProviderPoolService;

pub fn provider_pool_quota_metadata_provider_type(metadata_update: &Value) -> Option<String> {
    let object = metadata_update.as_object()?;
    let service = ProviderPoolService::with_builtin_adapters();
    let known_provider_type = service
        .provider_types()
        .find(|provider_type| object.contains_key(*provider_type))
        .map(ToOwned::to_owned);
    known_provider_type.or_else(|| {
        object
            .iter()
            .find(|(_, value)| value.is_object())
            .map(|(provider_type, _)| provider_type.clone())
    })
}
