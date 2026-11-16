use crate::host::ObservabilityHost;
use aether_admin_api::AdminAppState;
use aether_contracts::ContractError;

pub(super) use aether_admin_values::observability::stats::{
    build_admin_stats_leaderboard_response, build_admin_stats_user_group_leaderboard_response,
    build_api_key_leaderboard_items_from_summaries, build_model_leaderboard_items_from_summaries,
    build_user_leaderboard_items_from_summaries, compare_leaderboard_items,
    AdminStatsLeaderboardItem, AdminStatsLeaderboardNameMode, AdminStatsUserMetadata,
};

pub async fn load_user_leaderboard_metadata<H: ObservabilityHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    user_ids: &[String],
) -> Result<std::collections::BTreeMap<String, AdminStatsUserMetadata>, ContractError> {
    let mut metadata = std::collections::BTreeMap::new();

    if state.data().has_user_reader() {
        for user in state
            .data()
            .list_users_by_ids(user_ids)
            .await
            .map_err(crate::data_layer_error)?
        {
            let name = if !user.username.trim().is_empty() {
                user.username
            } else {
                user.email.unwrap_or(user.id.clone())
            };
            metadata.insert(
                user.id,
                AdminStatsUserMetadata {
                    name,
                    role: user.role,
                    is_active: user.is_active,
                    is_deleted: user.is_deleted,
                },
            );
        }
    }

    for user_id in user_ids {
        if metadata.contains_key(user_id) {
            continue;
        }
        let Some(user) = state.find_user_auth_by_id(user_id).await? else {
            continue;
        };
        let name = if !user.username.trim().is_empty() {
            user.username.clone()
        } else {
            user.email.clone().unwrap_or_else(|| user.id.clone())
        };
        metadata.insert(
            user.id.clone(),
            AdminStatsUserMetadata {
                name,
                role: user.role.clone(),
                is_active: user.is_active,
                is_deleted: user.is_deleted,
            },
        );
    }

    Ok(metadata)
}
