use crate::AppState;
use crate::GatewayError;

/// Admin-handler methods `Deref` puts within reach of `AdminAppState<'_>`.
///
/// `resolve_usage_user_group_member_ids` moved with its only caller: the
/// `user_group_id` scope resolver in `aether-admin-observability`. It only ever
/// read `GatewayDataState`, so it is `quota_scope.rs` there now.
impl AppState {
    pub(crate) async fn list_auth_api_key_snapshots_by_ids(
        &self,
        api_key_ids: &[String],
    ) -> Result<Vec<aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot>, GatewayError>
    {
        self.data
            .list_auth_api_key_snapshots_by_ids(api_key_ids)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }
}
