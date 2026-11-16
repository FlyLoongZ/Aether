use super::cache_types::AdminMonitoringCacheAffinityRecord;
use crate::host::ObservabilityHost;
use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;

pub async fn admin_monitoring_list_export_api_key_records_by_ids<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    api_key_ids: &[String],
) -> Result<
    std::collections::BTreeMap<
        String,
        aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
    >,
    ContractError,
> {
    if api_key_ids.is_empty() {
        return Ok(std::collections::BTreeMap::new());
    }

    Ok(state
        .data()
        .list_auth_api_key_export_records_by_ids(api_key_ids)
        .await
        .map_err(crate::data_layer_error)?
        .into_iter()
        .map(|record| (record.api_key_id.clone(), record))
        .collect())
}

async fn admin_monitoring_list_user_summaries_by_ids<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    user_ids: &[String],
) -> Result<
    std::collections::BTreeMap<String, aether_data_contracts::repository::users::StoredUserSummary>,
    ContractError,
> {
    if user_ids.is_empty() {
        return Ok(std::collections::BTreeMap::new());
    }

    Ok(state
        .data()
        .list_users_by_ids(user_ids)
        .await
        .map_err(crate::data_layer_error)?
        .into_iter()
        .map(|user| (user.id.clone(), user))
        .collect())
}

pub async fn admin_monitoring_load_affinity_identity_maps<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    affinities: &[AdminMonitoringCacheAffinityRecord],
) -> Result<
    (
        std::collections::BTreeMap<
            String,
            aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
        >,
        std::collections::BTreeMap<
            String,
            aether_data_contracts::repository::users::StoredUserSummary,
        >,
    ),
    ContractError,
> {
    let api_key_ids = affinities
        .iter()
        .map(|item| item.affinity_key.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let api_key_by_id =
        admin_monitoring_list_export_api_key_records_by_ids(state, &api_key_ids).await?;
    let user_ids = api_key_by_id
        .values()
        .map(|record| record.user_id.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let user_by_id = admin_monitoring_list_user_summaries_by_ids(state, &user_ids).await?;
    Ok((api_key_by_id, user_by_id))
}

pub async fn admin_monitoring_find_user_summary_by_id<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    user_id: &str,
) -> Result<Option<aether_data_contracts::repository::users::StoredUserSummary>, ContractError> {
    if user_id.trim().is_empty() {
        return Ok(None);
    }

    let user_ids = [user_id.to_string()];
    Ok(state
        .data()
        .list_users_by_ids(&user_ids)
        .await
        .map_err(crate::data_layer_error)?
        .into_iter()
        .next())
}
