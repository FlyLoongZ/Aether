//! The provider-type → quota-probe dispatch table.
//!
//! One entry per provider family that can report its own quota. The table is local to
//! [`refresh_provider_pool_quota_locally`] rather than a `const`, because its entries are
//! generic over the host: a `const` cannot name `H`, and erasing `H` behind `dyn` would
//! mean boxing the state as well as the future.
//!
//! Lookup is by the trimmed, lower-cased provider type, and an unknown type is `Ok(None)`
//! ("this provider has no quota API"), leaving the caller to decide. The supported set is
//! also published by `ProviderPoolService::supports_quota_refresh`, and the two must agree:
//! the crate's `provider_type_supports_quota_refresh` is what routes ask, so a provider
//! with a handler but no `supports` answer would be probed by nobody.

use std::future::Future;
use std::pin::Pin;

use super::antigravity::refresh_antigravity_provider_quota_locally;
use super::claude_code::refresh_claude_code_provider_quota_locally;
use super::codex::refresh_codex_provider_quota_locally;
use super::kiro::refresh_kiro_provider_quota_locally;
use super::xai::refresh_xai_provider_quota_locally;
use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_contracts::{ContractError, ProxySnapshot};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};

type ProviderQuotaRefreshFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<serde_json::Value>, ContractError>> + Send + 'a>>;

/// Probe one provider's quota through its family's handler.
///
/// `keys` is taken by value: each family consumes its keys into per-key result rows, and
/// the same key may be presented to a different endpoint on the next pass.
#[allow(clippy::type_complexity)]
pub async fn refresh_provider_pool_quota_locally<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    endpoint: &StoredProviderCatalogEndpoint,
    provider_type: &str,
    keys: Vec<StoredProviderCatalogKey>,
    proxy_override: Option<ProxySnapshot>,
) -> Result<Option<serde_json::Value>, ContractError> {
    let handlers: [(
        &str,
        for<'a> fn(
            &'a AdminAppState<'a, H>,
            &'a StoredProviderCatalogProvider,
            &'a StoredProviderCatalogEndpoint,
            Vec<StoredProviderCatalogKey>,
            Option<ProxySnapshot>,
        ) -> ProviderQuotaRefreshFuture<'a>,
    ); 5] = [
        (
            "antigravity",
            refresh_antigravity_provider_quota_locally_boxed,
        ),
        (
            "claude_code",
            refresh_claude_code_provider_quota_locally_boxed,
        ),
        ("codex", refresh_codex_provider_quota_locally_boxed),
        ("kiro", refresh_kiro_provider_quota_locally_boxed),
        ("xai", refresh_xai_provider_quota_locally_boxed),
    ];
    let normalized_provider_type = provider_type.trim().to_ascii_lowercase();
    let Some((_, handler)) = handlers
        .iter()
        .find(|(supported_provider_type, _)| *supported_provider_type == normalized_provider_type)
    else {
        return Ok(None);
    };
    handler(state, provider, endpoint, keys, proxy_override).await
}

fn refresh_antigravity_provider_quota_locally_boxed<'a, H: ProviderHost + ?Sized>(
    state: &'a AdminAppState<'a, H>,
    provider: &'a StoredProviderCatalogProvider,
    endpoint: &'a StoredProviderCatalogEndpoint,
    keys: Vec<StoredProviderCatalogKey>,
    proxy_override: Option<ProxySnapshot>,
) -> ProviderQuotaRefreshFuture<'a> {
    Box::pin(refresh_antigravity_provider_quota_locally(
        state,
        provider,
        endpoint,
        keys,
        proxy_override,
    ))
}

fn refresh_codex_provider_quota_locally_boxed<'a, H: ProviderHost + ?Sized>(
    state: &'a AdminAppState<'a, H>,
    provider: &'a StoredProviderCatalogProvider,
    endpoint: &'a StoredProviderCatalogEndpoint,
    keys: Vec<StoredProviderCatalogKey>,
    proxy_override: Option<ProxySnapshot>,
) -> ProviderQuotaRefreshFuture<'a> {
    Box::pin(refresh_codex_provider_quota_locally(
        state,
        provider,
        endpoint,
        keys,
        proxy_override,
    ))
}

fn refresh_claude_code_provider_quota_locally_boxed<'a, H: ProviderHost + ?Sized>(
    state: &'a AdminAppState<'a, H>,
    provider: &'a StoredProviderCatalogProvider,
    endpoint: &'a StoredProviderCatalogEndpoint,
    keys: Vec<StoredProviderCatalogKey>,
    proxy_override: Option<ProxySnapshot>,
) -> ProviderQuotaRefreshFuture<'a> {
    Box::pin(refresh_claude_code_provider_quota_locally(
        state,
        provider,
        endpoint,
        keys,
        proxy_override,
    ))
}

fn refresh_kiro_provider_quota_locally_boxed<'a, H: ProviderHost + ?Sized>(
    state: &'a AdminAppState<'a, H>,
    provider: &'a StoredProviderCatalogProvider,
    endpoint: &'a StoredProviderCatalogEndpoint,
    keys: Vec<StoredProviderCatalogKey>,
    proxy_override: Option<ProxySnapshot>,
) -> ProviderQuotaRefreshFuture<'a> {
    Box::pin(refresh_kiro_provider_quota_locally(
        state,
        provider,
        endpoint,
        keys,
        proxy_override,
    ))
}

fn refresh_xai_provider_quota_locally_boxed<'a, H: ProviderHost + ?Sized>(
    state: &'a AdminAppState<'a, H>,
    provider: &'a StoredProviderCatalogProvider,
    endpoint: &'a StoredProviderCatalogEndpoint,
    keys: Vec<StoredProviderCatalogKey>,
    proxy_override: Option<ProxySnapshot>,
) -> ProviderQuotaRefreshFuture<'a> {
    Box::pin(refresh_xai_provider_quota_locally(
        state,
        provider,
        endpoint,
        keys,
        proxy_override,
    ))
}
