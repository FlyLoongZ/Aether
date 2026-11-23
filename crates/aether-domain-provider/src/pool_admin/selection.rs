use aether_admin_api::AdminAppState;
use aether_domain_values::provider::pool as admin_provider_pool_pure;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use aether_gateway_handler_support::provider_key_auth::provider_key_is_oauth_managed;

use crate::host::ProviderHost;

pub(super) fn admin_pool_normalize_text(value: impl AsRef<str>) -> String {
    admin_provider_pool_pure::admin_pool_normalize_text(value)
}

fn admin_pool_derive_plan_tier<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key: &StoredProviderCatalogKey,
    provider_type: &str,
) -> Option<String> {
    if !provider_key_is_oauth_managed(key, provider_type) {
        return None;
    }

    // The one line the app used to spell here — decrypt the stored
    // `encrypted_auth_config` with the process key ring, parse it as an object —
    // is `ProviderHost::parse_catalog_auth_config_json`, which the pool routes
    // already ask for. Calling the key ring directly would have meant naming it
    // twice.
    let auth_config = state.parse_catalog_auth_config_json(key);
    aether_provider_pool::derive_plan_tier(provider_type, key, auth_config.as_ref())
}

pub(super) fn admin_pool_matches_quick_selector<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key: &StoredProviderCatalogKey,
    provider_type: &str,
    selector: &str,
) -> bool {
    let oauth_plan_type = admin_pool_derive_plan_tier(state, key, provider_type);
    admin_provider_pool_pure::admin_pool_matches_quick_selector(
        key,
        selector,
        oauth_plan_type.as_deref(),
        admin_provider_pool_pure::admin_pool_now_unix_secs(),
    )
}

pub(super) fn admin_pool_matches_search<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    key: &StoredProviderCatalogKey,
    provider_type: &str,
    search: Option<&str>,
) -> bool {
    let oauth_plan_type = admin_pool_derive_plan_tier(state, key, provider_type);
    admin_provider_pool_pure::admin_pool_matches_search(key, search, oauth_plan_type.as_deref())
}

pub(super) fn admin_pool_matches_catalog_search(
    key: &StoredProviderCatalogKey,
    search: Option<&str>,
) -> bool {
    let Some(search) = search else {
        return true;
    };
    let search = admin_pool_normalize_text(search);
    search.is_empty()
        || admin_pool_normalize_text(&key.name).contains(&search)
        || admin_pool_normalize_text(&key.id).contains(&search)
}

pub(super) fn admin_pool_sort_keys(keys: &mut [StoredProviderCatalogKey]) {
    admin_provider_pool_pure::admin_pool_sort_keys(keys)
}
