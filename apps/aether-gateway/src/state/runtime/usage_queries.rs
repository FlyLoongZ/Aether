use crate::{AppState, GatewayError};
use aether_data_contracts::repository::{candidates, usage};

impl AppState {
    pub(crate) async fn query_usage_analytics(
        &self,
        query: &usage::UsageAnalyticsQuery,
    ) -> Result<usage::StoredUsageAnalytics, GatewayError> {
        self.data
            .query_usage_analytics(query)
            .await
            .map_err(|err| match err {
                aether_data_contracts::DataLayerError::InvalidInput(message)
                    if query.view == usage::UsageAnalyticsView::DashboardCharts =>
                {
                    GatewayError::Client {
                        status: http::StatusCode::UNPROCESSABLE_ENTITY,
                        message,
                    }
                }
                err => GatewayError::Internal(err.to_string()),
            })
    }
    #[allow(dead_code)]
    pub(crate) async fn rebuild_api_key_usage_stats(&self) -> Result<u64, GatewayError> {
        self.data
            .rebuild_api_key_usage_stats()
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    #[allow(dead_code)]
    pub(crate) async fn rebuild_provider_api_key_usage_stats(&self) -> Result<u64, GatewayError> {
        self.data
            .rebuild_provider_api_key_usage_stats()
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn read_request_candidates_by_request_id(
        &self,
        request_id: &str,
    ) -> Result<Vec<candidates::StoredRequestCandidate>, GatewayError> {
        self.data
            .list_request_candidates_by_request_id(request_id)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn list_usage_audits(
        &self,
        query: &usage::UsageAuditListQuery,
    ) -> Result<Vec<usage::StoredRequestUsageAudit>, GatewayError> {
        self.data
            .list_usage_audits(query)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn summarize_usage_breakdown(
        &self,
        query: &usage::UsageBreakdownSummaryQuery,
    ) -> Result<Vec<usage::StoredUsageBreakdownSummaryRow>, GatewayError> {
        self.data
            .summarize_usage_breakdown(query)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    /// 健康监控时间线条：必须走数据库侧全窗口分桶聚合，不能用被 LIMIT 截断的事件样本。
    pub(crate) async fn aggregate_usage_health_timeline(
        &self,
        query: &usage::UsageHealthTimelineQuery,
    ) -> Result<Vec<usage::StoredUsageHealthTimelineRow>, GatewayError> {
        self.data
            .aggregate_usage_health_timeline(query)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn summarize_usage_totals_by_user_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<usage::StoredUsageUserTotals>, GatewayError> {
        self.data
            .summarize_usage_totals_by_user_ids(user_ids)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }

    pub(crate) async fn list_users_by_ids(
        &self,
        user_ids: &[String],
    ) -> Result<Vec<aether_data_contracts::repository::users::StoredUserSummary>, GatewayError>
    {
        self.data
            .list_users_by_ids(user_ids)
            .await
            .map_err(|err| GatewayError::Internal(err.to_string()))
    }
}
