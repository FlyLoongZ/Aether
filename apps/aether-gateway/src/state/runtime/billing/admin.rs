use super::{
    AppState, BillingPlanRecord, BillingPlanWriteInput, GatewayError, LocalMutationOutcome,
    UserDailyQuotaAvailabilityRecord, UserPlanEntitlementRecord,
};
use aether_domain_billing::state_mapping::local_mutation_outcome;

fn data_error(err: impl ToString) -> GatewayError {
    GatewayError::Internal(err.to_string())
}

impl AppState {
    pub(crate) async fn update_billing_plan(
        &self,
        plan_id: &str,
        input: &BillingPlanWriteInput,
    ) -> Result<LocalMutationOutcome<BillingPlanRecord>, GatewayError> {
        let outcome = self
            .data
            .update_billing_plan(plan_id, input)
            .await
            .map(local_mutation_outcome)
            .map_err(data_error)?;
        if matches!(&outcome, LocalMutationOutcome::Applied(_)) {
            self.invalidate_auth_context_cache();
        }
        Ok(outcome)
    }

    pub(crate) async fn list_user_plan_entitlements(
        &self,
        user_id: &str,
    ) -> Result<Option<Vec<UserPlanEntitlementRecord>>, GatewayError> {
        self.data
            .list_user_plan_entitlements(user_id)
            .await
            .map_err(data_error)
    }

    pub(crate) async fn find_user_daily_quota_availability(
        &self,
        user_id: &str,
    ) -> Result<Option<UserDailyQuotaAvailabilityRecord>, GatewayError> {
        let mut quota = self
            .data
            .find_user_daily_quota_availability(user_id)
            .await
            .map_err(data_error)?;
        if let Some(quota) = quota.as_mut() {
            quota.allow_wallet_overage = self
                .read_user_preferences(user_id)
                .await?
                .is_some_and(|preferences| preferences.allow_wallet_overage);
        }
        Ok(quota)
    }

    pub(crate) async fn find_user_daily_quota_availability_for_auth(
        &self,
        user_id: &str,
    ) -> Result<Option<UserDailyQuotaAvailabilityRecord>, GatewayError> {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return Ok(None);
        }
        let ttl = self.frontdoor_runtime_guards.auth_capacity_cache_ttl;
        if ttl.is_zero() {
            return self
                .find_user_daily_quota_availability_for_auth_uncached(user_id)
                .await;
        }
        self.auth_daily_quota_availability_cache
            .get_or_load(user_id.to_string(), ttl, || async move {
                let _permit = self.acquire_auth_snapshot_load_gate().await?;
                self.find_user_daily_quota_availability(user_id).await
            })
            .await
            .map_err(GatewayError::from)
    }

    pub(crate) async fn find_user_daily_quota_availability_for_auth_uncached(
        &self,
        user_id: &str,
    ) -> Result<Option<UserDailyQuotaAvailabilityRecord>, GatewayError> {
        let user_id = user_id.trim();
        if user_id.is_empty() {
            return Ok(None);
        }
        let _permit = self.acquire_auth_snapshot_load_gate().await?;
        self.find_user_daily_quota_availability(user_id).await
    }
}
