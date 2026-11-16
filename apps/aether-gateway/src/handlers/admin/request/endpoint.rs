use super::AdminAppState;
use crate::AppState;

/// Admin-handler methods `Deref` puts within reach of `AdminAppState<'_>`.
impl AppState {
    pub(crate) async fn build_admin_health_summary_payload(&self) -> Option<serde_json::Value> {
        crate::handlers::admin::endpoint::build_admin_health_summary_payload(&AdminAppState::new(
            self,
        ))
        .await
    }

    pub(crate) async fn build_admin_key_health_payload(
        &self,
        key_id: &str,
        api_format: Option<&str>,
    ) -> Option<serde_json::Value> {
        crate::handlers::admin::endpoint::build_admin_key_health_payload(
            &AdminAppState::new(self),
            key_id,
            api_format,
        )
        .await
    }

    pub(crate) async fn recover_admin_key_health(
        &self,
        key_id: &str,
        api_format: Option<&str>,
    ) -> Option<serde_json::Value> {
        crate::handlers::admin::endpoint::recover_admin_key_health(
            &AdminAppState::new(self),
            key_id,
            api_format,
        )
        .await
    }

    pub(crate) async fn recover_all_admin_key_health(&self) -> Option<serde_json::Value> {
        crate::handlers::admin::endpoint::recover_all_admin_key_health(&AdminAppState::new(self))
            .await
    }

    pub(crate) async fn build_admin_endpoint_health_status_payload(
        &self,
        lookback_hours: u64,
    ) -> Option<serde_json::Value> {
        crate::handlers::admin::endpoint::build_admin_endpoint_health_status_payload(
            &AdminAppState::new(self),
            lookback_hours,
        )
        .await
    }

    pub(crate) async fn build_admin_key_rpm_payload(
        &self,
        key_id: &str,
    ) -> Option<serde_json::Value> {
        crate::handlers::admin::endpoint::build_admin_key_rpm_payload(
            &AdminAppState::new(self),
            key_id,
        )
        .await
    }
}
