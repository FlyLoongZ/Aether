use crate::host::ObservabilityHost;
use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;
use aether_data_contracts::repository::usage::StoredRequestUsageAudit;
use std::collections::{BTreeMap, BTreeSet};

pub async fn admin_usage_provider_key_names<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    usage: &[StoredRequestUsageAudit],
) -> Result<BTreeMap<String, String>, ContractError> {
    if !state.data().has_provider_catalog_reader() {
        return Ok(BTreeMap::new());
    }

    let key_ids = usage
        .iter()
        .filter_map(|item| item.provider_api_key_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if key_ids.is_empty() {
        return Ok(BTreeMap::new());
    }

    Ok(state
        .list_provider_catalog_keys_by_ids(&key_ids)
        .await?
        .into_iter()
        .map(|key| (key.id, key.name))
        .collect())
}

pub async fn admin_usage_api_key_names<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    usage: &[StoredRequestUsageAudit],
) -> Result<BTreeMap<String, String>, ContractError> {
    if !state.data().has_auth_api_key_reader() {
        return Ok(BTreeMap::new());
    }

    let api_key_ids = usage
        .iter()
        .filter_map(|item| item.api_key_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if api_key_ids.is_empty() {
        return Ok(BTreeMap::new());
    }

    state.resolve_auth_api_key_names_by_ids(&api_key_ids).await
}
