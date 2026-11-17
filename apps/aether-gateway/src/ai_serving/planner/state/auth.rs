use super::PlannerAppState;
use crate::GatewayError;
pub(crate) use aether_gateway_data::auth::GatewayAuthApiKeySnapshot;

impl<'a> PlannerAppState<'a> {
    pub(crate) async fn read_auth_api_key_snapshot(
        self,
        user_id: &str,
        api_key_id: &str,
        now_unix_secs: u64,
    ) -> Result<Option<std::sync::Arc<GatewayAuthApiKeySnapshot>>, GatewayError> {
        self.app()
            .read_cached_auth_api_key_snapshot(user_id, api_key_id, now_unix_secs)
            .await
    }
}
