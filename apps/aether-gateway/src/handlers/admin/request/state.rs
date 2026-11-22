//! The admin host handle and the admin route result.
//!
//! `AdminAppState` is [`aether_admin_api::AdminAppState`] pinned to this process:
//!
//! ```ignore
//! type AdminAppState<'a> = aether_admin_api::AdminAppState<'a, AppState>;
//! ```
//!
//! The crate `Deref`s the handle to `AppState`, so every `state.<method>(..)` reaches
//! `AppState`'s own method; an inherent impl through the alias would be `E0116`, a
//! foreign trait impl on it `E0117`. `AdminHostCore for AppState` is the only place
//! that says this process is the admin host, and this file is the only place the admin
//! surface names `GatewayDataState`: the data-layer half of the trait is one
//! `self.data.<same name>(..)` line per method, with the data layer's return type and no
//! `map_err`, so the contract conversion stays in the calling crate.

use std::collections::BTreeMap;
use std::future::Future;

use aether_contracts::ContractError;
use aether_data_contracts::repository::auth::{
    AuthApiKeyExportSummary, CreateStandaloneApiKeyRecord, RotateAuthApiKeySecretRecord,
    StandaloneApiKeyExportListQuery, StoredAuthApiKeyExportRecord, StoredAuthApiKeySnapshot,
    UpdateStandaloneApiKeyBasicRecord, UpdateUserApiKeyBasicRecord,
};
use aether_data_contracts::repository::auth_modules::{
    CompareAndSwapLdapConfigResult, LdapBindPasswordUpdate, StoredLdapModuleConfig,
    StoredOAuthProviderModuleConfig,
};
use aether_data_contracts::repository::background_tasks::{
    BackgroundTaskListQuery, BackgroundTaskSummary, StoredBackgroundTaskEvent,
    StoredBackgroundTaskRun, StoredBackgroundTaskRunPage,
};
use aether_data_contracts::repository::billing::{
    AdminBillingMutationOutcome, BillingPlanRecord, BillingPlanWriteInput,
    PaymentGatewayConfigCasWriteInput, PaymentGatewayConfigRecord, ProviderExpenseInput,
    ProviderExpensePage, ProviderExpenseQuery, ProviderExpenseRecord, UserPlanEntitlementRecord,
};
use aether_data_contracts::repository::candidates::{
    DecisionTrace, PublicHealthTimelineBucket, StoredRequestCandidate,
};
use aether_data_contracts::repository::gemini_file_mappings::{
    GeminiFileMappingListQuery, GeminiFileMappingStats, StoredGeminiFileMapping,
    StoredGeminiFileMappingListPage,
};
use aether_data_contracts::repository::global_models::{
    AdminGlobalModelListQuery, AdminProviderModelListQuery, PublicGlobalModelQuery,
    StoredAdminGlobalModel, StoredAdminGlobalModelPage, StoredAdminProviderModel,
    StoredProviderActiveGlobalModel, StoredProviderModelStats, StoredPublicGlobalModelPage,
};
use aether_data_contracts::repository::management_tokens::{
    CreateManagementTokenRecord, ManagementTokenListQuery, RegenerateManagementTokenSecret,
    StoredManagementToken, StoredManagementTokenListPage, StoredManagementTokenWithUser,
    UpdateManagementTokenRecord,
};
use aether_data_contracts::repository::oauth_providers::{
    StoredOAuthProviderConfig, UpsertOAuthProviderConfigOutcome, UpsertOAuthProviderConfigRecord,
};
use aether_data_contracts::repository::pool_scores::{
    GetPoolMemberScoresByIdsQuery, ListPoolMemberScoresQuery, PoolMemberScoreUpsertMode,
    StoredPoolMemberScore, UpsertPoolMemberScore,
};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogKeyStats,
    StoredProviderCatalogProvider,
};
use aether_data_contracts::repository::proxy_nodes::StoredProxyNode;
use aether_data_contracts::repository::routing_profiles::{
    CreateRoutingGroupBindingRecord, CreateRoutingGroupRecord, CreateRoutingGroupVersionRecord,
    RoutingGroupBindingQuery, RoutingGroupLookupKey, StoredRoutingGroup, StoredRoutingGroupBinding,
    StoredRoutingGroupVersion, UpdateRoutingGroupBindingRecord,
};
use aether_data_contracts::repository::system::{
    AdminSystemStats, AdminSystemUsageAggregateImportMode, AdminSystemUsageAggregateImportSummary,
    AdminSystemUsageAggregateSnapshot, StoredSystemConfigEntry,
};
use aether_data_contracts::repository::usage::{
    ProviderApiKeyWindowUsageRequest, StoredDashboardSummary,
    StoredProviderApiKeyWindowUsageSummary, StoredProviderUsageSummary, StoredRequestUsageAudit,
    StoredUsageAuditAggregation, StoredUsageAuditSummary, StoredUsageCacheAffinityHitSummary,
    StoredUsageCacheAffinityIntervalRow, StoredUsageCacheHitSummary, StoredUsageCostSavingsSummary,
    StoredUsageDailySummary, StoredUsageDashboardAnalytics, StoredUsageErrorDistributionRow,
    StoredUsageLeaderboardSummary, StoredUsagePerformancePercentilesRow,
    StoredUsageProviderPerformance, StoredUsageTimeSeriesBucket, StoredUsageUserTotals,
    UsageAuditAggregationQuery, UsageAuditKeywordSearchQuery, UsageAuditListQuery,
    UsageAuditSummaryQuery, UsageBodyField, UsageCacheAffinityHitSummaryQuery,
    UsageCacheAffinityIntervalQuery, UsageCacheHitSummaryQuery, UsageCostSavingsSummaryQuery,
    UsageDailyHeatmapQuery, UsageDashboardAnalyticsQuery, UsageErrorDistributionQuery,
    UsageLeaderboardQuery, UsageMonitoringErrorCountQuery, UsageMonitoringErrorListQuery,
    UsagePerformancePercentilesQuery, UsageProviderPerformanceQuery, UsageTimeSeriesQuery,
};
use aether_data_contracts::repository::users::{
    StoredUserAuthRecord, StoredUserExportRow, StoredUserGroup, StoredUserGroupMember,
    StoredUserGroupMembership, StoredUserSummary, UpsertUserGroupRecord, UserExportListQuery,
    UserExportSummary,
};
use aether_data_contracts::repository::wallet::{
    AdjustWalletBalanceInBatchInput, AdminRedeemCodeBatchListQuery, AdminRedeemCodeListQuery,
    AdminUserWalletBalanceBatchUserOutcome, AdminWalletLedgerQuery, AdminWalletListQuery,
    CreateAdminRedeemCodeBatchInput, CreateAdminRedeemCodeBatchResult,
    CreatePlanPurchaseOrderInput, CreatePlanPurchaseOrderOutcome, DeleteAdminRedeemCodeBatchInput,
    DisableAdminRedeemCodeBatchInput, DisableAdminRedeemCodeInput,
    PrepareAdminUserWalletBalanceBatchInput, PrepareAdminUserWalletBalanceBatchOutcome,
    StoredAdminRedeemCode, StoredAdminRedeemCodeBatch, StoredAdminRedeemCodeBatchPage,
    StoredAdminRedeemCodePage, StoredAdminWalletLedgerPage, StoredAdminWalletListPage,
    StoredAdminWalletRefund, StoredWalletSnapshot, UpdateAdminWalletRefundGatewayInput,
    WalletMutationOutcome,
};
use aether_data_contracts::DataLayerError;
use aether_gateway_data::auth::GatewayAuthApiKeySnapshot;
use aether_gateway_data::state::{
    ReferralRefundPreview, ReferralReversalSummary, ReferralRewardRecord,
};
use aether_gateway_data::LocalMutationOutcome;
use aether_runtime_state::RuntimeState;
use serde_json::Value;

use crate::{AppState, GatewayError};

/// `AppState` is the admin host. Every method here is a delegation to the existing inherent
/// method, with the error narrowed to the cross-crate contract once at the boundary. `cfg(test)`
/// behaviour stays in the inherent methods: none of it may cross into `aether-admin-api`.
impl aether_admin_api::AdminHostCore for AppState {
    fn runtime(&self) -> &RuntimeState {
        self.runtime_state.as_ref()
    }

    // ---------------------------------------------------------------------
    // auth rows: API keys, auth modules, OAuth providers, user groups (`state/auth.rs`)
    // ---------------------------------------------------------------------
    fn compare_and_swap_ldap_module_config<'a>(
        &'a self,
        expected: Option<&'a StoredLdapModuleConfig>,
        replacement: &'a StoredLdapModuleConfig,
        bind_password_update: &'a LdapBindPasswordUpdate,
    ) -> impl Future<Output = Result<Option<CompareAndSwapLdapConfigResult>, DataLayerError>> + Send + 'a
    {
        self.data
            .compare_and_swap_ldap_module_config(expected, replacement, bind_password_update)
    }

    fn count_active_local_admin_users_with_valid_password<'a>(
        &'a self,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a {
        self.data
            .count_active_local_admin_users_with_valid_password()
    }

    fn count_auth_api_key_export_standalone_records<'a>(
        &'a self,
        is_active: Option<bool>,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a {
        self.data
            .count_auth_api_key_export_standalone_records(is_active)
    }

    fn create_management_token<'a>(
        &'a self,
        record: &'a CreateManagementTokenRecord,
    ) -> impl Future<Output = Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError>>
           + Send
           + 'a {
        self.data.create_management_token(record)
    }

    fn create_standalone_api_key<'a>(
        &'a self,
        record: CreateStandaloneApiKeyRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data.create_standalone_api_key(record)
    }

    fn data_count_locked_users_if_oauth_provider_disabled<'a>(
        &'a self,
        provider_type: &'a str,
        ldap_exclusive: bool,
    ) -> impl Future<Output = Result<usize, DataLayerError>> + Send + 'a {
        self.data
            .count_locked_users_if_oauth_provider_disabled(provider_type, ldap_exclusive)
    }

    fn data_create_user_group<'a>(
        &'a self,
        record: UpsertUserGroupRecord,
    ) -> impl Future<Output = Result<Option<StoredUserGroup>, DataLayerError>> + Send + 'a {
        self.data.create_user_group(record)
    }

    fn data_find_proxy_node<'a>(
        &'a self,
        node_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProxyNode>, DataLayerError>> + Send + 'a {
        self.data.find_proxy_node(node_id)
    }

    fn data_find_user_group_by_id<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserGroup>, DataLayerError>> + Send + 'a {
        self.data.find_user_group_by_id(group_id)
    }

    fn data_get_ldap_module_config<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Option<StoredLdapModuleConfig>, DataLayerError>> + Send + 'a
    {
        self.data.get_ldap_module_config()
    }

    fn data_get_oauth_provider_config<'a>(
        &'a self,
        provider_type: &'a str,
    ) -> impl Future<Output = Result<Option<StoredOAuthProviderConfig>, DataLayerError>> + Send + 'a
    {
        self.data.get_oauth_provider_config(provider_type)
    }

    fn data_list_auth_api_key_export_records_by_ids<'a>(
        &'a self,
        api_key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_auth_api_key_export_records_by_ids(api_key_ids)
    }

    fn data_list_auth_api_key_export_records_by_user_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_auth_api_key_export_records_by_user_ids(user_ids)
    }

    fn data_list_auth_api_key_export_standalone_records<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data.list_auth_api_key_export_standalone_records()
    }

    fn data_list_oauth_provider_configs<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredOAuthProviderConfig>, DataLayerError>> + Send + 'a
    {
        self.data.list_oauth_provider_configs()
    }

    fn data_list_proxy_nodes<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredProxyNode>, DataLayerError>> + Send + 'a {
        self.data.list_proxy_nodes()
    }

    fn data_replace_user_groups_for_user<'a>(
        &'a self,
        user_id: &'a str,
        group_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserGroup>, DataLayerError>> + Send + 'a {
        self.data.replace_user_groups_for_user(user_id, group_ids)
    }

    fn data_update_user_group<'a>(
        &'a self,
        group_id: &'a str,
        record: UpsertUserGroupRecord,
    ) -> impl Future<Output = Result<Option<StoredUserGroup>, DataLayerError>> + Send + 'a {
        self.data.update_user_group(group_id, record)
    }

    fn data_update_user_model_capability_settings<'a>(
        &'a self,
        user_id: &'a str,
        settings: Option<Value>,
    ) -> impl Future<Output = Result<Option<Value>, DataLayerError>> + Send + 'a {
        self.data
            .update_user_model_capability_settings(user_id, settings)
    }

    fn data_upsert_oauth_provider_config<'a>(
        &'a self,
        record: &'a UpsertOAuthProviderConfigRecord,
        ldap_exclusive: bool,
        force_disable: bool,
        locked_users_snapshot: usize,
    ) -> impl Future<Output = Result<Option<UpsertOAuthProviderConfigOutcome>, DataLayerError>> + Send + 'a
    {
        self.data.upsert_oauth_provider_config(
            record,
            ldap_exclusive,
            force_disable,
            locked_users_snapshot,
        )
    }

    fn delete_ldap_module_config_if_matches<'a>(
        &'a self,
        expected: &'a StoredLdapModuleConfig,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.delete_ldap_module_config_if_matches(expected)
    }

    fn delete_management_token<'a>(
        &'a self,
        token_id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.delete_management_token(token_id)
    }

    fn delete_oauth_provider_config_if_unlinked<'a>(
        &'a self,
        provider_type: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data
            .delete_oauth_provider_config_if_unlinked(provider_type)
    }

    fn delete_proxy_node<'a>(
        &'a self,
        node_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProxyNode>, DataLayerError>> + Send + 'a {
        self.data.delete_proxy_node(node_id)
    }

    fn delete_standalone_api_key<'a>(
        &'a self,
        api_key_id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.delete_standalone_api_key(api_key_id)
    }

    fn delete_user_api_key<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.delete_user_api_key(user_id, api_key_id)
    }

    fn delete_user_group<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.delete_user_group(group_id)
    }

    fn find_auth_api_key_export_standalone_record_by_id<'a>(
        &'a self,
        api_key_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .find_auth_api_key_export_standalone_record_by_id(api_key_id)
    }

    fn get_management_token_with_user<'a>(
        &'a self,
        token_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredManagementTokenWithUser>, DataLayerError>> + Send + 'a
    {
        self.data.get_management_token_with_user(token_id)
    }

    fn has_oauth_links_for_provider<'a>(
        &'a self,
        provider_type: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.has_oauth_links_for_provider(provider_type)
    }

    fn list_auth_api_key_export_records_by_name_search<'a>(
        &'a self,
        name_search: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_auth_api_key_export_records_by_name_search(name_search)
    }

    fn list_auth_api_key_export_standalone_records_page<'a>(
        &'a self,
        query: &'a StandaloneApiKeyExportListQuery,
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_auth_api_key_export_standalone_records_page(query)
    }

    fn list_auth_api_key_snapshots_by_ids<'a>(
        &'a self,
        api_key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeySnapshot>, DataLayerError>> + Send + 'a
    {
        self.data.list_auth_api_key_snapshots_by_ids(api_key_ids)
    }

    fn list_enabled_oauth_module_providers<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredOAuthProviderModuleConfig>, DataLayerError>> + Send + 'a
    {
        self.data.list_enabled_oauth_module_providers()
    }

    fn list_management_tokens<'a>(
        &'a self,
        query: &'a ManagementTokenListQuery,
    ) -> impl Future<Output = Result<StoredManagementTokenListPage, DataLayerError>> + Send + 'a
    {
        self.data.list_management_tokens(query)
    }

    fn list_user_group_members<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredUserGroupMember>, DataLayerError>> + Send + 'a {
        self.data.list_user_group_members(group_id)
    }

    fn list_user_group_memberships_by_user_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserGroupMembership>, DataLayerError>> + Send + 'a
    {
        self.data.list_user_group_memberships_by_user_ids(user_ids)
    }

    fn list_user_groups<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredUserGroup>, DataLayerError>> + Send + 'a {
        self.data.list_user_groups()
    }

    fn list_user_groups_by_ids<'a>(
        &'a self,
        group_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserGroup>, DataLayerError>> + Send + 'a {
        self.data.list_user_groups_by_ids(group_ids)
    }

    fn regenerate_management_token_secret<'a>(
        &'a self,
        mutation: &'a RegenerateManagementTokenSecret,
    ) -> impl Future<Output = Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError>>
           + Send
           + 'a {
        self.data.regenerate_management_token_secret(mutation)
    }

    fn replace_user_group_members<'a>(
        &'a self,
        group_id: &'a str,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserGroupMember>, DataLayerError>> + Send + 'a {
        self.data.replace_user_group_members(group_id, user_ids)
    }

    fn restore_api_key_if_matches<'a>(
        &'a self,
        expected: &'a StoredAuthApiKeyExportRecord,
        restored: &'a StoredAuthApiKeyExportRecord,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.restore_api_key_if_matches(expected, restored)
    }

    fn restore_user_group_if_matches<'a>(
        &'a self,
        expected: &'a StoredUserGroup,
        restored: &'a StoredUserGroup,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.restore_user_group_if_matches(expected, restored)
    }

    fn restore_user_groups_if_matches<'a>(
        &'a self,
        user_id: &'a str,
        expected_group_ids: &'a [String],
        restored_group_ids: &'a [String],
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data
            .restore_user_groups_if_matches(user_id, expected_group_ids, restored_group_ids)
    }

    fn rotate_auth_api_key_secret<'a>(
        &'a self,
        record: RotateAuthApiKeySecretRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data.rotate_auth_api_key_secret(record)
    }

    fn set_api_key_usage_totals<'a>(
        &'a self,
        api_key_id: &'a str,
        total_requests: u64,
        total_tokens: u64,
        total_cost_usd: f64,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .set_api_key_usage_totals(api_key_id, total_requests, total_tokens, total_cost_usd)
    }

    fn set_management_token_active<'a>(
        &'a self,
        token_id: &'a str,
        is_active: bool,
    ) -> impl Future<Output = Result<Option<StoredManagementToken>, DataLayerError>> + Send + 'a
    {
        self.data.set_management_token_active(token_id, is_active)
    }

    fn set_standalone_api_key_active<'a>(
        &'a self,
        api_key_id: &'a str,
        is_active: bool,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .set_standalone_api_key_active(api_key_id, is_active)
    }

    fn set_standalone_api_key_feature_settings<'a>(
        &'a self,
        api_key_id: &'a str,
        feature_settings: Option<Value>,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .set_standalone_api_key_feature_settings(api_key_id, feature_settings)
    }

    fn set_user_api_key_active<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        is_active: bool,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .set_user_api_key_active(user_id, api_key_id, is_active)
    }

    fn set_user_api_key_allowed_providers<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        allowed_providers: Option<Vec<String>>,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .set_user_api_key_allowed_providers(user_id, api_key_id, allowed_providers)
    }

    fn set_user_api_key_force_capabilities<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        force_capabilities: Option<Value>,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data
            .set_user_api_key_force_capabilities(user_id, api_key_id, force_capabilities)
    }

    fn set_user_api_key_locked<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        is_locked: bool,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data
            .set_user_api_key_locked(user_id, api_key_id, is_locked)
    }

    fn summarize_auth_api_key_export_non_standalone_records<'a>(
        &'a self,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<AuthApiKeyExportSummary, DataLayerError>> + Send + 'a {
        self.data
            .summarize_auth_api_key_export_non_standalone_records(now_unix_secs)
    }

    fn summarize_auth_api_key_export_standalone_records<'a>(
        &'a self,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<AuthApiKeyExportSummary, DataLayerError>> + Send + 'a {
        self.data
            .summarize_auth_api_key_export_standalone_records(now_unix_secs)
    }

    fn update_management_token<'a>(
        &'a self,
        record: &'a UpdateManagementTokenRecord,
    ) -> impl Future<Output = Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError>>
           + Send
           + 'a {
        self.data.update_management_token(record)
    }

    fn update_standalone_api_key_basic<'a>(
        &'a self,
        record: UpdateStandaloneApiKeyBasicRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data.update_standalone_api_key_basic(record)
    }

    fn update_user_api_key_basic<'a>(
        &'a self,
        record: UpdateUserApiKeyBasicRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a
    {
        self.data.update_user_api_key_basic(record)
    }

    fn update_user_feature_settings<'a>(
        &'a self,
        user_id: &'a str,
        settings: Option<Value>,
    ) -> impl Future<Output = Result<Option<Value>, DataLayerError>> + Send + 'a {
        self.data.update_user_feature_settings(user_id, settings)
    }

    // ---------------------------------------------------------------------
    // auth API-key cache (`state/auth_api_key_cache.rs`)
    // ---------------------------------------------------------------------
    fn read_auth_api_key_snapshot_by_key_hash_strong<'a>(
        &'a self,
        key_hash: &'a str,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<Option<GatewayAuthApiKeySnapshot>, DataLayerError>> + Send + 'a
    {
        self.data
            .read_auth_api_key_snapshot_by_key_hash_strong(key_hash, now_unix_secs)
    }

    // ---------------------------------------------------------------------
    // provider catalogue and management-token reads (`state/catalog.rs`)
    // ---------------------------------------------------------------------
    fn aggregate_finalized_request_candidate_timeline_by_endpoint_ids_since<'a>(
        &'a self,
        endpoint_ids: &'a [String],
        since_unix_secs: u64,
        until_unix_secs: u64,
        segments: u32,
    ) -> impl Future<Output = Result<Vec<PublicHealthTimelineBucket>, DataLayerError>> + Send + 'a
    {
        self.data
            .aggregate_finalized_request_candidate_timeline_by_endpoint_ids_since(
                endpoint_ids,
                since_unix_secs,
                until_unix_secs,
                segments,
            )
    }

    fn data_list_provider_catalog_endpoints_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_provider_catalog_endpoints_by_provider_ids(provider_ids)
    }

    fn data_list_provider_catalog_key_summaries_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_provider_catalog_key_summaries_by_provider_ids(provider_ids)
    }

    fn data_list_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, DataLayerError>> + Send + 'a
    {
        self.data.list_provider_catalog_keys_by_ids(key_ids)
    }

    fn data_list_provider_catalog_keys_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_provider_catalog_keys_by_provider_ids(provider_ids)
    }

    fn data_list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, DataLayerError>> + Send + 'a
    {
        self.data.list_provider_catalog_providers(active_only)
    }

    fn delete_expired_gemini_file_mappings<'a>(
        &'a self,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<usize, DataLayerError>> + Send + 'a {
        self.data.delete_expired_gemini_file_mappings(now_unix_secs)
    }

    fn delete_gemini_file_mapping_by_id<'a>(
        &'a self,
        mapping_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredGeminiFileMapping>, DataLayerError>> + Send + 'a
    {
        self.data.delete_gemini_file_mapping_by_id(mapping_id)
    }

    fn list_finalized_request_candidates_by_endpoint_ids_since<'a>(
        &'a self,
        endpoint_ids: &'a [String],
        since_unix_secs: u64,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoredRequestCandidate>, DataLayerError>> + Send + 'a {
        self.data
            .list_finalized_request_candidates_by_endpoint_ids_since(
                endpoint_ids,
                since_unix_secs,
                limit,
            )
    }

    fn list_gemini_file_mappings<'a>(
        &'a self,
        query: &'a GeminiFileMappingListQuery,
    ) -> impl Future<Output = Result<StoredGeminiFileMappingListPage, DataLayerError>> + Send + 'a
    {
        self.data.list_gemini_file_mappings(query)
    }

    fn list_provider_catalog_key_stats_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKeyStats>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_provider_catalog_key_stats_by_provider_ids(provider_ids)
    }

    fn list_recent_request_candidates<'a>(
        &'a self,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoredRequestCandidate>, DataLayerError>> + Send + 'a {
        self.data.list_recent_request_candidates(limit)
    }

    fn list_request_candidates_by_provider_id<'a>(
        &'a self,
        provider_id: &'a str,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoredRequestCandidate>, DataLayerError>> + Send + 'a {
        self.data
            .list_request_candidates_by_provider_id(provider_id, limit)
    }

    fn list_request_candidates_by_request_id<'a>(
        &'a self,
        request_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredRequestCandidate>, DataLayerError>> + Send + 'a {
        self.data.list_request_candidates_by_request_id(request_id)
    }

    fn summarize_gemini_file_mappings<'a>(
        &'a self,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<GeminiFileMappingStats, DataLayerError>> + Send + 'a {
        self.data.summarize_gemini_file_mappings(now_unix_secs)
    }

    // ---------------------------------------------------------------------
    // capability flags and cache resets (`GatewayDataState` in `state/core.rs`)
    // ---------------------------------------------------------------------
    fn clear_provider_catalog_cache(&self) {
        self.data.clear_provider_catalog_cache();
    }

    fn data_has_auth_api_key_reader(&self) -> bool {
        self.data.has_auth_api_key_reader()
    }

    fn data_list_system_config_entries<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredSystemConfigEntry>, DataLayerError>> + Send + 'a
    {
        self.data.list_system_config_entries()
    }

    fn export_admin_system_usage_aggregates<'a>(
        &'a self,
    ) -> impl Future<Output = Result<AdminSystemUsageAggregateSnapshot, DataLayerError>> + Send + 'a
    {
        self.data.export_admin_system_usage_aggregates()
    }

    fn find_system_config_value_strong<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Future<Output = Result<Option<Value>, DataLayerError>> + Send + 'a {
        self.data.find_system_config_value_strong(key)
    }

    fn has_auth_api_key_writer(&self) -> bool {
        self.data.has_auth_api_key_writer()
    }

    fn has_auth_module_writer(&self) -> bool {
        self.data.has_auth_module_writer()
    }

    fn has_backends(&self) -> bool {
        self.data.has_backends()
    }

    fn has_background_task_writer(&self) -> bool {
        self.data.has_background_task_writer()
    }

    fn has_gemini_file_mapping_reader(&self) -> bool {
        self.data.has_gemini_file_mapping_reader()
    }

    fn has_gemini_file_mapping_writer(&self) -> bool {
        self.data.has_gemini_file_mapping_writer()
    }

    fn has_global_model_reader(&self) -> bool {
        self.data.has_global_model_reader()
    }

    fn has_global_model_writer(&self) -> bool {
        self.data.has_global_model_writer()
    }

    fn has_management_token_reader(&self) -> bool {
        self.data.has_management_token_reader()
    }

    fn has_management_token_writer(&self) -> bool {
        self.data.has_management_token_writer()
    }

    fn has_pool_score_reader(&self) -> bool {
        self.data.has_pool_score_reader()
    }

    fn has_pool_score_writer(&self) -> bool {
        self.data.has_pool_score_writer()
    }

    fn has_provider_catalog_reader(&self) -> bool {
        self.data.has_provider_catalog_reader()
    }

    fn has_provider_catalog_writer(&self) -> bool {
        self.data.has_provider_catalog_writer()
    }

    fn has_proxy_node_reader(&self) -> bool {
        self.data.has_proxy_node_reader()
    }

    fn has_proxy_node_writer(&self) -> bool {
        self.data.has_proxy_node_writer()
    }

    fn has_request_candidate_reader(&self) -> bool {
        self.data.has_request_candidate_reader()
    }

    fn has_request_candidate_writer(&self) -> bool {
        self.data.has_request_candidate_writer()
    }

    fn has_routing_group_reader(&self) -> bool {
        self.data.has_routing_group_reader()
    }

    fn has_routing_group_writer(&self) -> bool {
        self.data.has_routing_group_writer()
    }

    fn has_system_config_store(&self) -> bool {
        self.data.has_system_config_store()
    }

    fn has_usage_reader(&self) -> bool {
        self.data.has_usage_reader()
    }

    fn has_user_reader(&self) -> bool {
        self.data.has_user_reader()
    }

    fn has_wallet_reader(&self) -> bool {
        self.data.has_wallet_reader()
    }

    fn has_wallet_writer(&self) -> bool {
        self.data.has_wallet_writer()
    }

    fn import_admin_system_usage_aggregates<'a>(
        &'a self,
        snapshot: &'a AdminSystemUsageAggregateSnapshot,
        user_id_map: &'a BTreeMap<String, String>,
        api_key_id_map: &'a BTreeMap<String, String>,
        mode: AdminSystemUsageAggregateImportMode,
    ) -> impl Future<Output = Result<AdminSystemUsageAggregateImportSummary, DataLayerError>> + Send + 'a
    {
        self.data
            .import_admin_system_usage_aggregates(snapshot, user_id_map, api_key_id_map, mode)
    }

    fn read_admin_system_stats<'a>(
        &'a self,
    ) -> impl Future<Output = Result<AdminSystemStats, DataLayerError>> + Send + 'a {
        self.data.read_admin_system_stats()
    }

    // ---------------------------------------------------------------------
    // global and provider model rows (`state/models.rs`)
    // ---------------------------------------------------------------------
    fn data_list_admin_global_models<'a>(
        &'a self,
        query: &'a AdminGlobalModelListQuery,
    ) -> impl Future<Output = Result<StoredAdminGlobalModelPage, DataLayerError>> + Send + 'a {
        self.data.list_admin_global_models(query)
    }

    fn data_list_admin_provider_models<'a>(
        &'a self,
        query: &'a AdminProviderModelListQuery,
    ) -> impl Future<Output = Result<Vec<StoredAdminProviderModel>, DataLayerError>> + Send + 'a
    {
        self.data.list_admin_provider_models(query)
    }

    fn get_admin_global_model_by_id<'a>(
        &'a self,
        global_model_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminGlobalModel>, DataLayerError>> + Send + 'a
    {
        self.data.get_admin_global_model_by_id(global_model_id)
    }

    fn get_admin_global_model_by_name<'a>(
        &'a self,
        model_name: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminGlobalModel>, DataLayerError>> + Send + 'a
    {
        self.data.get_admin_global_model_by_name(model_name)
    }

    fn get_admin_provider_model<'a>(
        &'a self,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderModel>, DataLayerError>> + Send + 'a
    {
        self.data.get_admin_provider_model(provider_id, model_id)
    }

    fn list_active_global_model_ids_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderActiveGlobalModel>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_active_global_model_ids_by_provider_ids(provider_ids)
    }

    fn list_admin_provider_available_source_models<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredAdminProviderModel>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_admin_provider_available_source_models(provider_id)
    }

    fn list_admin_provider_models_by_global_model_id<'a>(
        &'a self,
        global_model_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredAdminProviderModel>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_admin_provider_models_by_global_model_id(global_model_id)
    }

    fn list_provider_model_stats<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderModelStats>, DataLayerError>> + Send + 'a
    {
        self.data.list_provider_model_stats(provider_ids)
    }

    fn list_public_global_models<'a>(
        &'a self,
        query: &'a PublicGlobalModelQuery,
    ) -> impl Future<Output = Result<StoredPublicGlobalModelPage, DataLayerError>> + Send + 'a {
        self.data.list_public_global_models(query)
    }

    // ---------------------------------------------------------------------
    // pool-member scores (`state/pool_scores.rs`)
    // ---------------------------------------------------------------------
    fn get_pool_member_scores_by_ids<'a>(
        &'a self,
        query: &'a GetPoolMemberScoresByIdsQuery,
    ) -> impl Future<Output = Result<Vec<StoredPoolMemberScore>, DataLayerError>> + Send + 'a {
        self.data.get_pool_member_scores_by_ids(query)
    }

    fn list_pool_member_scores<'a>(
        &'a self,
        query: &'a ListPoolMemberScoresQuery,
    ) -> impl Future<Output = Result<Vec<StoredPoolMemberScore>, DataLayerError>> + Send + 'a {
        self.data.list_pool_member_scores(query)
    }

    fn upsert_pool_member_score<'a>(
        &'a self,
        score: UpsertPoolMemberScore,
    ) -> impl Future<Output = Result<Option<StoredPoolMemberScore>, DataLayerError>> + Send + 'a
    {
        self.data.upsert_pool_member_score(score)
    }

    fn upsert_pool_member_score_with_mode<'a>(
        &'a self,
        score: UpsertPoolMemberScore,
        mode: PoolMemberScoreUpsertMode,
    ) -> impl Future<Output = Result<Option<StoredPoolMemberScore>, DataLayerError>> + Send + 'a
    {
        self.data.upsert_pool_member_score_with_mode(score, mode)
    }

    // ---------------------------------------------------------------------
    // referral rewards (`state/referrals.rs`)
    // ---------------------------------------------------------------------
    fn referral_order_reversal_summary<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<Output = Result<ReferralReversalSummary, DataLayerError>> + Send + 'a {
        self.data.referral_order_reversal_summary(order_id)
    }

    fn referral_refund_preview<'a>(
        &'a self,
        order_id: &'a str,
        amount: f64,
    ) -> impl Future<Output = Result<Vec<ReferralRefundPreview>, DataLayerError>> + Send + 'a {
        self.data.referral_refund_preview(order_id, amount)
    }

    fn reverse_referral_rewards_for_order<'a>(
        &'a self,
        order_id: &'a str,
        amount_usd: f64,
    ) -> impl Future<Output = Result<Vec<ReferralRewardRecord>, DataLayerError>> + Send + 'a {
        self.data
            .reverse_referral_rewards_for_order(order_id, amount_usd)
    }

    fn settle_paid_order_referral_rewards<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<Output = Result<Vec<ReferralRewardRecord>, DataLayerError>> + Send + 'a {
        self.data.settle_paid_order_referral_rewards(order_id)
    }

    // ---------------------------------------------------------------------
    // routing groups and bindings (`state/routing_profiles.rs`)
    // ---------------------------------------------------------------------
    fn create_routing_group_binding<'a>(
        &'a self,
        record: CreateRoutingGroupBindingRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroupBinding>, DataLayerError>> + Send + 'a
    {
        self.data.create_routing_group_binding(record)
    }

    fn create_routing_group_version<'a>(
        &'a self,
        record: CreateRoutingGroupVersionRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroupVersion>, DataLayerError>> + Send + 'a
    {
        self.data.create_routing_group_version(record)
    }

    fn data_create_routing_group<'a>(
        &'a self,
        record: CreateRoutingGroupRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroup>, DataLayerError>> + Send + 'a {
        self.data.create_routing_group(record)
    }

    fn data_find_routing_group<'a>(
        &'a self,
        lookup: RoutingGroupLookupKey<'a>,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroup>, DataLayerError>> + Send + 'a {
        self.data.find_routing_group(lookup)
    }

    fn delete_routing_group<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.delete_routing_group(id)
    }

    fn delete_routing_group_binding<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data.delete_routing_group_binding(id)
    }

    fn list_routing_group_bindings<'a>(
        &'a self,
        query: &'a RoutingGroupBindingQuery,
    ) -> impl Future<Output = Result<Vec<StoredRoutingGroupBinding>, DataLayerError>> + Send + 'a
    {
        self.data.list_routing_group_bindings(query)
    }

    fn list_routing_group_versions<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredRoutingGroupVersion>, DataLayerError>> + Send + 'a
    {
        self.data.list_routing_group_versions(group_id)
    }

    fn list_routing_groups<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredRoutingGroup>, DataLayerError>> + Send + 'a {
        self.data.list_routing_groups()
    }

    fn update_routing_group_binding<'a>(
        &'a self,
        id: &'a str,
        patch: UpdateRoutingGroupBindingRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroupBinding>, DataLayerError>> + Send + 'a
    {
        self.data.update_routing_group_binding(id, patch)
    }

    // ---------------------------------------------------------------------
    // usage, monitoring, background tasks and system rows (`state/runtime.rs`)
    // ---------------------------------------------------------------------
    fn aggregate_usage_audits<'a>(
        &'a self,
        query: &'a UsageAuditAggregationQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageAuditAggregation>, DataLayerError>> + Send + 'a
    {
        self.data.aggregate_usage_audits(query)
    }

    fn compare_and_swap_payment_gateway_config<'a>(
        &'a self,
        input: &'a PaymentGatewayConfigCasWriteInput,
    ) -> impl Future<
        Output = Result<AdminBillingMutationOutcome<PaymentGatewayConfigRecord>, DataLayerError>,
    > + Send
           + 'a {
        self.data.compare_and_swap_payment_gateway_config(input)
    }

    fn count_export_users<'a>(
        &'a self,
        query: &'a UserExportListQuery,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a {
        self.data.count_export_users(query)
    }

    fn count_monitoring_usage_errors<'a>(
        &'a self,
        query: &'a UsageMonitoringErrorCountQuery,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a {
        self.data.count_monitoring_usage_errors(query)
    }

    fn count_usage_audits<'a>(
        &'a self,
        query: &'a UsageAuditListQuery,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a {
        self.data.count_usage_audits(query)
    }

    fn count_usage_audits_by_keyword_search<'a>(
        &'a self,
        query: &'a UsageAuditKeywordSearchQuery,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a {
        self.data.count_usage_audits_by_keyword_search(query)
    }

    fn create_admin_redeem_code_batch<'a>(
        &'a self,
        input: CreateAdminRedeemCodeBatchInput,
    ) -> impl Future<Output = Result<Option<CreateAdminRedeemCodeBatchResult>, DataLayerError>> + Send + 'a
    {
        self.data.create_admin_redeem_code_batch(input)
    }

    fn create_billing_plan<'a>(
        &'a self,
        input: &'a BillingPlanWriteInput,
    ) -> impl Future<Output = Result<AdminBillingMutationOutcome<BillingPlanRecord>, DataLayerError>>
           + Send
           + 'a {
        self.data.create_billing_plan(input)
    }

    fn create_plan_purchase_order<'a>(
        &'a self,
        input: CreatePlanPurchaseOrderInput,
    ) -> impl Future<Output = Result<Option<CreatePlanPurchaseOrderOutcome>, DataLayerError>> + Send + 'a
    {
        self.data.create_plan_purchase_order(input)
    }

    fn create_provider_expense<'a>(
        &'a self,
        input: &'a ProviderExpenseInput,
    ) -> impl Future<
        Output = Result<AdminBillingMutationOutcome<ProviderExpenseRecord>, DataLayerError>,
    > + Send
           + 'a {
        self.data.create_provider_expense(input)
    }

    fn data_find_background_task_run<'a>(
        &'a self,
        run_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredBackgroundTaskRun>, DataLayerError>> + Send + 'a
    {
        self.data.find_background_task_run(run_id)
    }

    fn data_list_non_admin_export_users<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredUserExportRow>, DataLayerError>> + Send + 'a {
        self.data.list_non_admin_export_users()
    }

    fn data_list_users_by_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserSummary>, DataLayerError>> + Send + 'a {
        self.data.list_users_by_ids(user_ids)
    }

    fn data_read_user_feature_settings<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<Value>, DataLayerError>> + Send + 'a {
        self.data.read_user_feature_settings(user_id)
    }

    fn delete_admin_redeem_code_batch<'a>(
        &'a self,
        input: DeleteAdminRedeemCodeBatchInput,
    ) -> impl Future<
        Output = Result<Option<WalletMutationOutcome<StoredAdminRedeemCodeBatch>>, DataLayerError>,
    > + Send
           + 'a {
        self.data.delete_admin_redeem_code_batch(input)
    }

    fn delete_billing_plan<'a>(
        &'a self,
        plan_id: &'a str,
    ) -> impl Future<Output = Result<AdminBillingMutationOutcome<()>, DataLayerError>> + Send + 'a
    {
        self.data.delete_billing_plan(plan_id)
    }

    fn disable_admin_redeem_code<'a>(
        &'a self,
        input: DisableAdminRedeemCodeInput,
    ) -> impl Future<
        Output = Result<Option<WalletMutationOutcome<StoredAdminRedeemCode>>, DataLayerError>,
    > + Send
           + 'a {
        self.data.disable_admin_redeem_code(input)
    }

    fn disable_admin_redeem_code_batch<'a>(
        &'a self,
        input: DisableAdminRedeemCodeBatchInput,
    ) -> impl Future<
        Output = Result<Option<WalletMutationOutcome<StoredAdminRedeemCodeBatch>>, DataLayerError>,
    > + Send
           + 'a {
        self.data.disable_admin_redeem_code_batch(input)
    }

    fn find_admin_redeem_code_batch<'a>(
        &'a self,
        batch_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminRedeemCodeBatch>, DataLayerError>> + Send + 'a
    {
        self.data.find_admin_redeem_code_batch(batch_id)
    }

    fn find_billing_plan<'a>(
        &'a self,
        plan_id: &'a str,
    ) -> impl Future<Output = Result<Option<BillingPlanRecord>, DataLayerError>> + Send + 'a {
        self.data.find_billing_plan(plan_id)
    }

    fn find_export_user_by_id<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserExportRow>, DataLayerError>> + Send + 'a {
        self.data.find_export_user_by_id(user_id)
    }

    fn find_request_usage_body_by_id<'a>(
        &'a self,
        usage_id: &'a str,
        field: UsageBodyField,
    ) -> impl Future<Output = Result<Option<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a
    {
        self.data.find_request_usage_body_by_id(usage_id, field)
    }

    fn find_request_usage_by_id<'a>(
        &'a self,
        usage_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a
    {
        self.data.find_request_usage_by_id(usage_id)
    }

    fn list_admin_redeem_code_batches<'a>(
        &'a self,
        query: &'a AdminRedeemCodeBatchListQuery,
    ) -> impl Future<Output = Result<StoredAdminRedeemCodeBatchPage, DataLayerError>> + Send + 'a
    {
        self.data.list_admin_redeem_code_batches(query)
    }

    fn list_admin_redeem_codes<'a>(
        &'a self,
        query: &'a AdminRedeemCodeListQuery,
    ) -> impl Future<Output = Result<StoredAdminRedeemCodePage, DataLayerError>> + Send + 'a {
        self.data.list_admin_redeem_codes(query)
    }

    fn list_admin_wallet_ledger<'a>(
        &'a self,
        query: &'a AdminWalletLedgerQuery,
    ) -> impl Future<Output = Result<StoredAdminWalletLedgerPage, DataLayerError>> + Send + 'a {
        self.data.list_admin_wallet_ledger(query)
    }

    fn list_admin_wallets<'a>(
        &'a self,
        query: &'a AdminWalletListQuery,
    ) -> impl Future<Output = Result<StoredAdminWalletListPage, DataLayerError>> + Send + 'a {
        self.data.list_admin_wallets(query)
    }

    fn list_background_task_events<'a>(
        &'a self,
        run_id: &'a str,
        offset: usize,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoredBackgroundTaskEvent>, DataLayerError>> + Send + 'a
    {
        self.data.list_background_task_events(run_id, offset, limit)
    }

    fn list_background_task_runs<'a>(
        &'a self,
        query: &'a BackgroundTaskListQuery,
    ) -> impl Future<Output = Result<StoredBackgroundTaskRunPage, DataLayerError>> + Send + 'a {
        self.data.list_background_task_runs(query)
    }

    fn list_billing_plans<'a>(
        &'a self,
        include_disabled: bool,
    ) -> impl Future<Output = Result<Option<Vec<BillingPlanRecord>>, DataLayerError>> + Send + 'a
    {
        self.data.list_billing_plans(include_disabled)
    }

    fn list_export_users<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredUserExportRow>, DataLayerError>> + Send + 'a {
        self.data.list_export_users()
    }

    fn list_export_users_page<'a>(
        &'a self,
        query: &'a UserExportListQuery,
    ) -> impl Future<Output = Result<Vec<StoredUserExportRow>, DataLayerError>> + Send + 'a {
        self.data.list_export_users_page(query)
    }

    fn list_monitoring_usage_errors<'a>(
        &'a self,
        query: &'a UsageMonitoringErrorListQuery,
    ) -> impl Future<Output = Result<Vec<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a
    {
        self.data.list_monitoring_usage_errors(query)
    }

    fn list_provider_expenses<'a>(
        &'a self,
        query: &'a ProviderExpenseQuery,
    ) -> impl Future<Output = Result<Option<ProviderExpensePage>, DataLayerError>> + Send + 'a {
        self.data.list_provider_expenses(query)
    }

    fn list_request_usage_by_ids<'a>(
        &'a self,
        usage_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a
    {
        self.data.list_request_usage_by_ids(usage_ids)
    }

    fn list_usage_audits<'a>(
        &'a self,
        query: &'a UsageAuditListQuery,
    ) -> impl Future<Output = Result<Vec<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a
    {
        self.data.list_usage_audits(query)
    }

    fn list_usage_audits_by_keyword_search<'a>(
        &'a self,
        query: &'a UsageAuditKeywordSearchQuery,
    ) -> impl Future<Output = Result<Vec<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a
    {
        self.data.list_usage_audits_by_keyword_search(query)
    }

    fn list_usage_cache_affinity_intervals<'a>(
        &'a self,
        query: &'a UsageCacheAffinityIntervalQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageCacheAffinityIntervalRow>, DataLayerError>> + Send + 'a
    {
        self.data.list_usage_cache_affinity_intervals(query)
    }

    fn list_user_auth_by_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserAuthRecord>, DataLayerError>> + Send + 'a {
        self.data.list_user_auth_by_ids(user_ids)
    }

    fn list_user_plan_entitlements_with_history<'a>(
        &'a self,
        user_id: &'a str,
        include_inactive: bool,
    ) -> impl Future<Output = Result<Option<Vec<UserPlanEntitlementRecord>>, DataLayerError>> + Send + 'a
    {
        self.data
            .list_user_plan_entitlements_with_history(user_id, include_inactive)
    }

    fn list_wallets_by_api_key_ids<'a>(
        &'a self,
        api_key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredWalletSnapshot>, DataLayerError>> + Send + 'a {
        self.data.list_wallets_by_api_key_ids(api_key_ids)
    }

    fn list_wallets_by_user_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredWalletSnapshot>, DataLayerError>> + Send + 'a {
        self.data.list_wallets_by_user_ids(user_ids)
    }

    fn query_dashboard_analytics<'a>(
        &'a self,
        query: &'a UsageDashboardAnalyticsQuery,
    ) -> impl Future<Output = Result<StoredUsageDashboardAnalytics, DataLayerError>> + Send + 'a
    {
        self.data.query_dashboard_analytics(query)
    }

    fn query_dashboard_summary<'a>(
        &'a self,
        query: &'a UsageDashboardAnalyticsQuery,
    ) -> impl Future<Output = Result<StoredDashboardSummary, DataLayerError>> + Send + 'a {
        self.data.query_dashboard_summary(query)
    }

    fn read_admin_user_behavior_event_counts<'a>(
        &'a self,
        user_id: &'a str,
        cutoff_unix_secs: u64,
    ) -> impl Future<Output = Result<BTreeMap<String, u64>, DataLayerError>> + Send + 'a {
        self.data
            .read_admin_user_behavior_event_counts(user_id, cutoff_unix_secs)
    }

    fn read_decision_trace<'a>(
        &'a self,
        request_id: &'a str,
        attempted_only: bool,
    ) -> impl Future<Output = Result<Option<DecisionTrace>, DataLayerError>> + Send + 'a {
        self.data.read_decision_trace(request_id, attempted_only)
    }

    fn read_request_usage_audit_shallow<'a>(
        &'a self,
        request_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a
    {
        self.data.read_request_usage_audit_shallow(request_id)
    }

    fn request_cancel_background_task_run<'a>(
        &'a self,
        run_id: &'a str,
        updated_at: u64,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a {
        self.data
            .request_cancel_background_task_run(run_id, updated_at)
    }

    fn revoke_user_plan_entitlement<'a>(
        &'a self,
        user_id: &'a str,
        entitlement_id: &'a str,
    ) -> impl Future<Output = Result<AdminBillingMutationOutcome<()>, DataLayerError>> + Send + 'a
    {
        self.data
            .revoke_user_plan_entitlement(user_id, entitlement_id)
    }

    fn set_billing_plan_enabled<'a>(
        &'a self,
        plan_id: &'a str,
        enabled: bool,
    ) -> impl Future<Output = Result<AdminBillingMutationOutcome<BillingPlanRecord>, DataLayerError>>
           + Send
           + 'a {
        self.data.set_billing_plan_enabled(plan_id, enabled)
    }

    fn summarize_background_task_runs<'a>(
        &'a self,
    ) -> impl Future<Output = Result<BackgroundTaskSummary, DataLayerError>> + Send + 'a {
        self.data.summarize_background_task_runs()
    }

    fn summarize_export_users<'a>(
        &'a self,
    ) -> impl Future<Output = Result<UserExportSummary, DataLayerError>> + Send + 'a {
        self.data.summarize_export_users()
    }

    fn summarize_provider_usage_since<'a>(
        &'a self,
        provider_id: &'a str,
        since_unix_secs: u64,
    ) -> impl Future<Output = Result<StoredProviderUsageSummary, DataLayerError>> + Send + 'a {
        self.data
            .summarize_provider_usage_since(provider_id, since_unix_secs)
    }

    fn summarize_usage_audits<'a>(
        &'a self,
        query: &'a UsageAuditSummaryQuery,
    ) -> impl Future<Output = Result<StoredUsageAuditSummary, DataLayerError>> + Send + 'a {
        self.data.summarize_usage_audits(query)
    }

    fn summarize_usage_by_provider_api_key_windows<'a>(
        &'a self,
        requests: &'a [ProviderApiKeyWindowUsageRequest],
    ) -> impl Future<Output = Result<Vec<StoredProviderApiKeyWindowUsageSummary>, DataLayerError>>
           + Send
           + 'a {
        self.data
            .summarize_usage_by_provider_api_key_windows(requests)
    }

    fn summarize_usage_cache_affinity_hit_summary<'a>(
        &'a self,
        query: &'a UsageCacheAffinityHitSummaryQuery,
    ) -> impl Future<Output = Result<StoredUsageCacheAffinityHitSummary, DataLayerError>> + Send + 'a
    {
        self.data.summarize_usage_cache_affinity_hit_summary(query)
    }

    fn summarize_usage_cache_hit_summary<'a>(
        &'a self,
        query: &'a UsageCacheHitSummaryQuery,
    ) -> impl Future<Output = Result<StoredUsageCacheHitSummary, DataLayerError>> + Send + 'a {
        self.data.summarize_usage_cache_hit_summary(query)
    }

    fn summarize_usage_cost_savings<'a>(
        &'a self,
        query: &'a UsageCostSavingsSummaryQuery,
    ) -> impl Future<Output = Result<StoredUsageCostSavingsSummary, DataLayerError>> + Send + 'a
    {
        self.data.summarize_usage_cost_savings(query)
    }

    fn summarize_usage_daily_heatmap<'a>(
        &'a self,
        query: &'a UsageDailyHeatmapQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageDailySummary>, DataLayerError>> + Send + 'a
    {
        self.data.summarize_usage_daily_heatmap(query)
    }

    fn summarize_usage_error_distribution<'a>(
        &'a self,
        query: &'a UsageErrorDistributionQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageErrorDistributionRow>, DataLayerError>> + Send + 'a
    {
        self.data.summarize_usage_error_distribution(query)
    }

    fn summarize_usage_leaderboard<'a>(
        &'a self,
        query: &'a UsageLeaderboardQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageLeaderboardSummary>, DataLayerError>> + Send + 'a
    {
        self.data.summarize_usage_leaderboard(query)
    }

    fn summarize_usage_performance_percentiles<'a>(
        &'a self,
        query: &'a UsagePerformancePercentilesQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsagePerformancePercentilesRow>, DataLayerError>>
           + Send
           + 'a {
        self.data.summarize_usage_performance_percentiles(query)
    }

    fn summarize_usage_provider_performance<'a>(
        &'a self,
        query: &'a UsageProviderPerformanceQuery,
    ) -> impl Future<Output = Result<StoredUsageProviderPerformance, DataLayerError>> + Send + 'a
    {
        self.data.summarize_usage_provider_performance(query)
    }

    fn summarize_usage_time_series<'a>(
        &'a self,
        query: &'a UsageTimeSeriesQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageTimeSeriesBucket>, DataLayerError>> + Send + 'a
    {
        self.data.summarize_usage_time_series(query)
    }

    fn summarize_usage_totals_by_user_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUsageUserTotals>, DataLayerError>> + Send + 'a {
        self.data.summarize_usage_totals_by_user_ids(user_ids)
    }

    fn update_admin_wallet_refund_gateway<'a>(
        &'a self,
        input: UpdateAdminWalletRefundGatewayInput,
    ) -> impl Future<
        Output = Result<Option<WalletMutationOutcome<StoredAdminWalletRefund>>, DataLayerError>,
    > + Send
           + 'a {
        self.data.update_admin_wallet_refund_gateway(input)
    }

    fn void_provider_expense<'a>(
        &'a self,
        id: &'a str,
        operator: Option<&'a str>,
    ) -> impl Future<
        Output = Result<AdminBillingMutationOutcome<ProviderExpenseRecord>, DataLayerError>,
    > + Send
           + 'a {
        self.data.void_provider_expense(id, operator)
    }

    // ---------------------------------------------------------------------
    // gemini file mappings (`gemini_file_mapping.rs`)
    // ---------------------------------------------------------------------

    fn upsert_gemini_file_mapping_and_cache<'a>(
        &'a self,
        file_name: &'a str,
        key_id: &'a str,
        user_id: Option<&'a str>,
        display_name: Option<&'a str>,
        mime_type: Option<&'a str>,
    ) -> impl Future<Output = Result<(), DataLayerError>> + Send + 'a {
        aether_gateway_data::gemini_file_mapping::upsert_gemini_file_mapping_and_cache(
            self.data.as_ref(),
            self.runtime_state.as_ref(),
            file_name,
            key_id,
            user_id,
            display_name,
            mime_type,
        )
    }

    // ---------------------------------------------------------------------
    // wallet-batch idempotency: app-level, not data-layer
    // ---------------------------------------------------------------------

    fn get_admin_user_wallet_balance_batch<'a>(
        &'a self,
        admin_user_id: &'a str,
        idempotency_key: &'a str,
        request_fingerprint: &'a str,
    ) -> impl Future<Output = Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, ContractError>>
           + Send
           + 'a {
        async move {
            AppState::get_admin_user_wallet_balance_batch(
                self,
                admin_user_id,
                idempotency_key,
                request_fingerprint,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn prepare_admin_user_wallet_balance_batch<'a>(
        &'a self,
        input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> impl Future<Output = Result<PrepareAdminUserWalletBalanceBatchOutcome, ContractError>> + Send + 'a
    {
        async move {
            AppState::prepare_admin_user_wallet_balance_batch(self, input)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }

    fn record_admin_user_wallet_balance_batch_failure<'a>(
        &'a self,
        admin_user_id: &'a str,
        idempotency_key: &'a str,
        user_id: &'a str,
        reason: &'a str,
    ) -> impl Future<Output = Result<AdminUserWalletBalanceBatchUserOutcome, ContractError>> + Send + 'a
    {
        async move {
            AppState::record_admin_user_wallet_balance_batch_failure(
                self,
                admin_user_id,
                idempotency_key,
                user_id,
                reason,
            )
            .await
            .map_err(GatewayError::into_contract_error)
        }
    }

    fn adjust_admin_user_wallet_balance_batch_user<'a>(
        &'a self,
        input: AdjustWalletBalanceInBatchInput,
    ) -> impl Future<Output = Result<AdminUserWalletBalanceBatchUserOutcome, ContractError>> + Send + 'a
    {
        async move {
            AppState::adjust_admin_user_wallet_balance_batch_user(self, input)
                .await
                .map_err(GatewayError::into_contract_error)
        }
    }
}

pub(crate) use crate::admin_api::AdminRouteResult;
