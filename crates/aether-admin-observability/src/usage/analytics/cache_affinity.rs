use crate::host::ObservabilityHost;
use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;
use aether_data_contracts::repository::usage::{
    StoredUsageCacheAffinityIntervalRow, UsageCacheAffinityIntervalGroupBy,
    UsageCacheAffinityIntervalQuery,
};

pub async fn list_usage_cache_affinity_intervals<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    hours: u32,
    group_by: UsageCacheAffinityIntervalGroupBy,
    user_id: Option<&str>,
    api_key_id: Option<&str>,
) -> Result<Vec<StoredUsageCacheAffinityIntervalRow>, ContractError> {
    let now_unix_secs = u64::try_from(chrono::Utc::now().timestamp()).unwrap_or_default();
    state
        .data()
        .list_usage_cache_affinity_intervals(&UsageCacheAffinityIntervalQuery {
            created_from_unix_secs: now_unix_secs.saturating_sub(u64::from(hours) * 3600),
            created_until_unix_secs: now_unix_secs.saturating_add(1),
            group_by,
            user_id: user_id.map(ToOwned::to_owned),
            api_key_id: api_key_id.map(ToOwned::to_owned),
        })
        .await
        .map_err(crate::data_layer_error)
}
