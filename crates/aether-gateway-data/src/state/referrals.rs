use aether_data::backend::ReferralDataState;
use aether_data::DataLayerError;

use super::GatewayDataState;

pub use aether_data::backend::{
    ReferralAdminOverviewStats, ReferralAdminStats, ReferralReconciliationSummary,
    ReferralRefundPreview, ReferralRelationshipListQuery, ReferralRelationshipRecord,
    ReferralReversalSummary, ReferralRewardConfig, ReferralRewardDetail, ReferralRewardListQuery,
    ReferralRewardRecord, ReferralUserDashboard,
};

/// 本地账号注册与邀请返利绑定的输入。
///
/// 这些字段会在数据层注册事务里一次性消费；用结构体承载后，`unlimited`
/// 这类同类型布尔/字符串参数不再依赖位置区分。
pub struct LocalAuthRegistration<'a> {
    pub email: Option<String>,
    pub email_verified: bool,
    pub username: String,
    pub password_hash: String,
    pub initial_gift_usd: f64,
    pub unlimited: bool,
    pub invite_code: Option<&'a str>,
    pub source: Option<serde_json::Value>,
    pub config: Option<ReferralRewardConfig>,
    pub privacy_version: Option<&'a str>,
    pub default_group_id: Option<&'a str>,
}

impl GatewayDataState {
    pub async fn register_local_auth_user_with_referral(
        &self,
        input: LocalAuthRegistration<'_>,
    ) -> Result<
        Option<(
            aether_data_contracts::repository::users::StoredUserAuthRecord,
            aether_data_contracts::repository::wallet::StoredWalletSnapshot,
            bool,
        )>,
        DataLayerError,
    > {
        self.referrals()
            .register_local_auth_user_with_referral(
                input.email,
                input.email_verified,
                input.username,
                input.password_hash,
                input.initial_gift_usd,
                input.unlimited,
                input.invite_code,
                input.source,
                input.config,
                input.privacy_version,
                input.default_group_id,
            )
            .await
    }
    pub async fn update_referral_settings(
        &self,
        values: serde_json::Map<String, serde_json::Value>,
    ) -> Result<(), DataLayerError> {
        self.referrals().update_referral_settings(values).await
    }

    pub async fn validate_referral_invite_code(
        &self,
        code: Option<&str>,
    ) -> Result<(), DataLayerError> {
        self.referrals().validate_referral_invite_code(code).await
    }

    pub async fn settle_paid_order_referral_rewards(
        &self,
        order_id: &str,
    ) -> Result<Vec<ReferralRewardRecord>, DataLayerError> {
        self.referrals()
            .settle_paid_order_referral_rewards(order_id)
            .await
    }

    pub async fn settle_registration_referral_rewards(
        &self,
        user_id: &str,
    ) -> Result<Vec<ReferralRewardRecord>, DataLayerError> {
        self.referrals()
            .settle_registration_referral_rewards(user_id)
            .await
    }

    pub async fn referral_refund_preview(
        &self,
        order_id: &str,
        amount: f64,
    ) -> Result<Vec<ReferralRefundPreview>, DataLayerError> {
        self.referrals()
            .referral_refund_preview(order_id, amount)
            .await
    }

    pub async fn referral_order_reversal_summary(
        &self,
        order_id: &str,
    ) -> Result<aether_data::backend::ReferralReversalSummary, DataLayerError> {
        self.referrals()
            .referral_order_reversal_summary(order_id)
            .await
    }

    fn referrals(&self) -> ReferralDataState<'_> {
        ReferralDataState::new(self.backends.as_ref())
    }

    pub fn has_referral_data_backend(&self) -> bool {
        self.referrals().has_referral_data_backend()
    }

    /// Whether the refund risk gate may treat referral risk data as available.
    ///
    /// Production builds answer from the real database backend. A testkit
    /// fixture built with an empty referral-risk model has no rows to read, so
    /// previews legitimately return no rewards and reversals are no-ops; that
    /// is an available-but-empty backend, not a missing one.
    pub fn has_referral_risk_data_backend(&self) -> bool {
        #[cfg(any(test, feature = "testkit"))]
        if self.referral_risk_empty_fixture {
            return true;
        }
        self.has_referral_data_backend()
    }

    pub async fn record_user_privacy_policy_acceptance(
        &self,
        user_id: &str,
        version: &str,
    ) -> Result<bool, DataLayerError> {
        self.referrals()
            .record_user_privacy_policy_acceptance(user_id, version)
            .await
    }

    pub async fn referral_dashboard(
        &self,
        user_id: &str,
    ) -> Result<Option<ReferralUserDashboard>, DataLayerError> {
        self.referrals().referral_dashboard(user_id).await
    }

    pub async fn list_admin_referral_relationships(
        &self,
        query: ReferralRelationshipListQuery,
    ) -> Result<Option<(Vec<ReferralRelationshipRecord>, u64, ReferralAdminStats)>, DataLayerError>
    {
        self.referrals()
            .list_admin_referral_relationships(query)
            .await
    }

    pub async fn list_admin_referral_rewards(
        &self,
        query: ReferralRewardListQuery,
    ) -> Result<Option<(Vec<ReferralRewardRecord>, u64, ReferralAdminStats)>, DataLayerError> {
        self.referrals().list_admin_referral_rewards(query).await
    }

    pub async fn referral_admin_overview_stats(
        &self,
    ) -> Result<Option<ReferralAdminOverviewStats>, DataLayerError> {
        self.referrals().referral_admin_overview_stats().await
    }
    pub async fn referral_reward_detail(
        &self,
        reward_id: &str,
    ) -> Result<Option<ReferralRewardDetail>, DataLayerError> {
        self.referrals().referral_reward_detail(reward_id).await
    }

    pub async fn retry_referral_reward(
        &self,
        reward_id: &str,
        operator_id: Option<&str>,
        note: Option<&str>,
    ) -> Result<Option<ReferralRewardRecord>, DataLayerError> {
        self.referrals()
            .retry_referral_reward(reward_id, operator_id, note)
            .await
    }

    pub async fn void_referral_reward(
        &self,
        reward_id: &str,
        operator_id: Option<&str>,
        note: Option<&str>,
    ) -> Result<Option<ReferralRewardRecord>, DataLayerError> {
        self.referrals()
            .void_referral_reward(reward_id, operator_id, note)
            .await
    }

    pub async fn reverse_referral_rewards_for_order(
        &self,
        order_id: &str,
        amount_usd: f64,
    ) -> Result<Vec<ReferralRewardRecord>, DataLayerError> {
        self.referrals()
            .reverse_referral_rewards_for_order(order_id, amount_usd)
            .await
    }

    pub async fn reconcile_referral_rewards_once(
        &self,
        reward_config: Option<ReferralRewardConfig>,
    ) -> Result<ReferralReconciliationSummary, DataLayerError> {
        self.referrals()
            .reconcile_referral_rewards_once(reward_config)
            .await
    }
}
