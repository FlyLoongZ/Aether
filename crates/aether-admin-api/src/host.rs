//! The host capabilities the admin handler surface needs.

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

/// What an admin handler may ask of the process it runs in. Kept narrow: adding a method
/// obliges every host in every test to answer it, and family capabilities get their own
/// traits.
///
/// The data layer is the larger half. Each method in the groups below is one data-state
/// operation an admin crate actually calls, under the data layer's own name, with the same
/// arguments and the same `DataLayerError`: no conversion, no cache invalidation, nothing of
/// its own. `impl AdminHostCore for AppState` forwards each one in a single line, so the
/// concrete data-state type never crosses into this crate and a handler cannot reach an
/// operation no admin route needs.
///
/// Four spellings the surface obeys:
///
/// - the `has_*` flags and `clear_provider_catalog_cache` are synchronous, exactly as on the
///   data state, because they only read which backends are wired.
/// - async methods spell `impl Future + Send` by hand: `async fn` in a trait does not promise
///   `Send`, and admin handlers do await these inside spawned tasks.
/// - a borrowed argument takes the receiver's lifetime. The data layer's futures already
///   borrow their inputs for the duration of the call, so one `'a` per method is the whole
///   story and no call site has to name a second lifetime.
/// - the `data_`-prefixed methods keep a prefix because the plain name is already taken in the
///   same bound set: an admin family trait declares it with different behaviour
///   (`list_provider_catalog_providers`, `upsert_oauth_provider_config`), an
///   `aether-system-config` port does (`data_get_ldap_module_config`,
///   `data_get_oauth_provider_config`, `data_list_auth_api_key_export_records_by_ids`), a
///   public host does (`data_read_user_feature_settings`,
///   `data_update_user_model_capability_settings`), or `AppState` has a `pub(crate)` inherent
///   method of that name that does more than forward (cache invalidation, `GatewayError`).
///   Two same-named trait methods in one bound set are `E0034` at every call site, so those
///   keep a prefix and the admin crates spell `state.data_<name>(..)`.
///
/// There is no `data()` here: an admin handler reaches the data layer only through the methods
/// above, never through a handle it could call anything on. The handle itself still exists for
/// the families that build their own traits on it — the public routes and the backup task — as
/// [`crate::AdminDataAccess`], a separate trait this one does not require.
///
/// The wallet-batch operations are the exception: they are the host's, not the data layer's,
/// and they return [`ContractError`].
pub trait AdminHostCore: Send + Sync {
    /// The runtime-state backends (cache / queue / epoch).
    fn runtime(&self) -> &RuntimeState;

    // ---------------------------------------------------------------------
    // auth rows: API keys, auth modules, OAuth providers, user groups (`state/auth.rs`)
    // ---------------------------------------------------------------------
    fn compare_and_swap_ldap_module_config<'a>(
        &'a self,
        expected: Option<&'a StoredLdapModuleConfig>,
        replacement: &'a StoredLdapModuleConfig,
        bind_password_update: &'a LdapBindPasswordUpdate,
    ) -> impl Future<Output = Result<Option<CompareAndSwapLdapConfigResult>, DataLayerError>> + Send + 'a;

    fn count_active_local_admin_users_with_valid_password<'a>(
        &'a self,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a;

    fn count_auth_api_key_export_standalone_records<'a>(
        &'a self,
        is_active: Option<bool>,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a;

    fn create_management_token<'a>(
        &'a self,
        record: &'a CreateManagementTokenRecord,
    ) -> impl Future<Output = Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError>>
           + Send
           + 'a;

    fn create_standalone_api_key<'a>(
        &'a self,
        record: CreateStandaloneApiKeyRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn data_count_locked_users_if_oauth_provider_disabled<'a>(
        &'a self,
        provider_type: &'a str,
        ldap_exclusive: bool,
    ) -> impl Future<Output = Result<usize, DataLayerError>> + Send + 'a;

    fn data_create_user_group<'a>(
        &'a self,
        record: UpsertUserGroupRecord,
    ) -> impl Future<Output = Result<Option<StoredUserGroup>, DataLayerError>> + Send + 'a;

    fn data_find_proxy_node<'a>(
        &'a self,
        node_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProxyNode>, DataLayerError>> + Send + 'a;

    fn data_find_user_group_by_id<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserGroup>, DataLayerError>> + Send + 'a;

    fn data_get_ldap_module_config<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Option<StoredLdapModuleConfig>, DataLayerError>> + Send + 'a;

    fn data_get_oauth_provider_config<'a>(
        &'a self,
        provider_type: &'a str,
    ) -> impl Future<Output = Result<Option<StoredOAuthProviderConfig>, DataLayerError>> + Send + 'a;

    fn data_list_auth_api_key_export_records_by_ids<'a>(
        &'a self,
        api_key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn data_list_auth_api_key_export_records_by_user_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn data_list_auth_api_key_export_standalone_records<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn data_list_oauth_provider_configs<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredOAuthProviderConfig>, DataLayerError>> + Send + 'a;

    fn data_list_proxy_nodes<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredProxyNode>, DataLayerError>> + Send + 'a;

    fn data_replace_user_groups_for_user<'a>(
        &'a self,
        user_id: &'a str,
        group_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserGroup>, DataLayerError>> + Send + 'a;

    fn data_update_user_group<'a>(
        &'a self,
        group_id: &'a str,
        record: UpsertUserGroupRecord,
    ) -> impl Future<Output = Result<Option<StoredUserGroup>, DataLayerError>> + Send + 'a;

    fn data_update_user_model_capability_settings<'a>(
        &'a self,
        user_id: &'a str,
        settings: Option<Value>,
    ) -> impl Future<Output = Result<Option<Value>, DataLayerError>> + Send + 'a;

    fn data_upsert_oauth_provider_config<'a>(
        &'a self,
        record: &'a UpsertOAuthProviderConfigRecord,
        ldap_exclusive: bool,
        force_disable: bool,
        locked_users_snapshot: usize,
    ) -> impl Future<Output = Result<Option<UpsertOAuthProviderConfigOutcome>, DataLayerError>> + Send + 'a;

    fn delete_ldap_module_config_if_matches<'a>(
        &'a self,
        expected: &'a StoredLdapModuleConfig,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn delete_management_token<'a>(
        &'a self,
        token_id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn delete_oauth_provider_config_if_unlinked<'a>(
        &'a self,
        provider_type: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn delete_proxy_node<'a>(
        &'a self,
        node_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredProxyNode>, DataLayerError>> + Send + 'a;

    fn delete_standalone_api_key<'a>(
        &'a self,
        api_key_id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn delete_user_api_key<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn delete_user_group<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn find_auth_api_key_export_standalone_record_by_id<'a>(
        &'a self,
        api_key_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn get_management_token_with_user<'a>(
        &'a self,
        token_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredManagementTokenWithUser>, DataLayerError>> + Send + 'a;

    fn has_oauth_links_for_provider<'a>(
        &'a self,
        provider_type: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn list_auth_api_key_export_records_by_name_search<'a>(
        &'a self,
        name_search: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn list_auth_api_key_export_standalone_records_page<'a>(
        &'a self,
        query: &'a StandaloneApiKeyExportListQuery,
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn list_auth_api_key_snapshots_by_ids<'a>(
        &'a self,
        api_key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredAuthApiKeySnapshot>, DataLayerError>> + Send + 'a;

    fn list_enabled_oauth_module_providers<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredOAuthProviderModuleConfig>, DataLayerError>> + Send + 'a;

    fn list_management_tokens<'a>(
        &'a self,
        query: &'a ManagementTokenListQuery,
    ) -> impl Future<Output = Result<StoredManagementTokenListPage, DataLayerError>> + Send + 'a;

    fn list_user_group_members<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredUserGroupMember>, DataLayerError>> + Send + 'a;

    fn list_user_group_memberships_by_user_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserGroupMembership>, DataLayerError>> + Send + 'a;

    fn list_user_groups<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredUserGroup>, DataLayerError>> + Send + 'a;

    fn list_user_groups_by_ids<'a>(
        &'a self,
        group_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserGroup>, DataLayerError>> + Send + 'a;

    fn regenerate_management_token_secret<'a>(
        &'a self,
        mutation: &'a RegenerateManagementTokenSecret,
    ) -> impl Future<Output = Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError>>
           + Send
           + 'a;

    fn replace_user_group_members<'a>(
        &'a self,
        group_id: &'a str,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserGroupMember>, DataLayerError>> + Send + 'a;

    fn restore_api_key_if_matches<'a>(
        &'a self,
        expected: &'a StoredAuthApiKeyExportRecord,
        restored: &'a StoredAuthApiKeyExportRecord,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn restore_user_group_if_matches<'a>(
        &'a self,
        expected: &'a StoredUserGroup,
        restored: &'a StoredUserGroup,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn restore_user_groups_if_matches<'a>(
        &'a self,
        user_id: &'a str,
        expected_group_ids: &'a [String],
        restored_group_ids: &'a [String],
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn rotate_auth_api_key_secret<'a>(
        &'a self,
        record: RotateAuthApiKeySecretRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn set_api_key_usage_totals<'a>(
        &'a self,
        api_key_id: &'a str,
        total_requests: u64,
        total_tokens: u64,
        total_cost_usd: f64,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn set_management_token_active<'a>(
        &'a self,
        token_id: &'a str,
        is_active: bool,
    ) -> impl Future<Output = Result<Option<StoredManagementToken>, DataLayerError>> + Send + 'a;

    fn set_standalone_api_key_active<'a>(
        &'a self,
        api_key_id: &'a str,
        is_active: bool,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn set_standalone_api_key_feature_settings<'a>(
        &'a self,
        api_key_id: &'a str,
        feature_settings: Option<Value>,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn set_user_api_key_active<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        is_active: bool,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn set_user_api_key_allowed_providers<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        allowed_providers: Option<Vec<String>>,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn set_user_api_key_force_capabilities<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        force_capabilities: Option<Value>,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn set_user_api_key_locked<'a>(
        &'a self,
        user_id: &'a str,
        api_key_id: &'a str,
        is_locked: bool,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn summarize_auth_api_key_export_non_standalone_records<'a>(
        &'a self,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<AuthApiKeyExportSummary, DataLayerError>> + Send + 'a;

    fn summarize_auth_api_key_export_standalone_records<'a>(
        &'a self,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<AuthApiKeyExportSummary, DataLayerError>> + Send + 'a;

    fn update_management_token<'a>(
        &'a self,
        record: &'a UpdateManagementTokenRecord,
    ) -> impl Future<Output = Result<LocalMutationOutcome<StoredManagementToken>, DataLayerError>>
           + Send
           + 'a;

    fn update_standalone_api_key_basic<'a>(
        &'a self,
        record: UpdateStandaloneApiKeyBasicRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn update_user_api_key_basic<'a>(
        &'a self,
        record: UpdateUserApiKeyBasicRecord,
    ) -> impl Future<Output = Result<Option<StoredAuthApiKeyExportRecord>, DataLayerError>> + Send + 'a;

    fn update_user_feature_settings<'a>(
        &'a self,
        user_id: &'a str,
        settings: Option<Value>,
    ) -> impl Future<Output = Result<Option<Value>, DataLayerError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // auth API-key cache (`state/auth_api_key_cache.rs`)
    // ---------------------------------------------------------------------
    fn read_auth_api_key_snapshot_by_key_hash_strong<'a>(
        &'a self,
        key_hash: &'a str,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<Option<GatewayAuthApiKeySnapshot>, DataLayerError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // provider catalogue and management-token reads (`state/catalog.rs`)
    // ---------------------------------------------------------------------
    fn aggregate_finalized_request_candidate_timeline_by_endpoint_ids_since<'a>(
        &'a self,
        endpoint_ids: &'a [String],
        since_unix_secs: u64,
        until_unix_secs: u64,
        segments: u32,
    ) -> impl Future<Output = Result<Vec<PublicHealthTimelineBucket>, DataLayerError>> + Send + 'a;

    fn data_list_provider_catalog_endpoints_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogEndpoint>, DataLayerError>> + Send + 'a;

    fn data_list_provider_catalog_key_summaries_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, DataLayerError>> + Send + 'a;

    fn data_list_provider_catalog_keys_by_ids<'a>(
        &'a self,
        key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, DataLayerError>> + Send + 'a;

    fn data_list_provider_catalog_keys_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKey>, DataLayerError>> + Send + 'a;

    fn data_list_provider_catalog_providers<'a>(
        &'a self,
        active_only: bool,
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogProvider>, DataLayerError>> + Send + 'a;

    fn delete_expired_gemini_file_mappings<'a>(
        &'a self,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<usize, DataLayerError>> + Send + 'a;

    fn delete_gemini_file_mapping_by_id<'a>(
        &'a self,
        mapping_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredGeminiFileMapping>, DataLayerError>> + Send + 'a;

    fn list_finalized_request_candidates_by_endpoint_ids_since<'a>(
        &'a self,
        endpoint_ids: &'a [String],
        since_unix_secs: u64,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoredRequestCandidate>, DataLayerError>> + Send + 'a;

    fn list_gemini_file_mappings<'a>(
        &'a self,
        query: &'a GeminiFileMappingListQuery,
    ) -> impl Future<Output = Result<StoredGeminiFileMappingListPage, DataLayerError>> + Send + 'a;

    fn list_provider_catalog_key_stats_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderCatalogKeyStats>, DataLayerError>> + Send + 'a;

    fn list_recent_request_candidates<'a>(
        &'a self,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoredRequestCandidate>, DataLayerError>> + Send + 'a;

    fn list_request_candidates_by_provider_id<'a>(
        &'a self,
        provider_id: &'a str,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoredRequestCandidate>, DataLayerError>> + Send + 'a;

    fn list_request_candidates_by_request_id<'a>(
        &'a self,
        request_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredRequestCandidate>, DataLayerError>> + Send + 'a;

    fn summarize_gemini_file_mappings<'a>(
        &'a self,
        now_unix_secs: u64,
    ) -> impl Future<Output = Result<GeminiFileMappingStats, DataLayerError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // capability flags and cache resets (`state/core.rs`)
    // ---------------------------------------------------------------------
    fn clear_provider_catalog_cache(&self);

    fn data_has_auth_api_key_reader(&self) -> bool;

    fn data_list_system_config_entries<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredSystemConfigEntry>, DataLayerError>> + Send + 'a;

    fn export_admin_system_usage_aggregates<'a>(
        &'a self,
    ) -> impl Future<Output = Result<AdminSystemUsageAggregateSnapshot, DataLayerError>> + Send + 'a;

    fn find_system_config_value_strong<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Future<Output = Result<Option<Value>, DataLayerError>> + Send + 'a;

    fn has_auth_api_key_writer(&self) -> bool;

    fn has_auth_module_writer(&self) -> bool;

    fn has_backends(&self) -> bool;

    fn has_background_task_writer(&self) -> bool;

    fn has_gemini_file_mapping_reader(&self) -> bool;

    fn has_gemini_file_mapping_writer(&self) -> bool;

    fn has_global_model_reader(&self) -> bool;

    fn has_global_model_writer(&self) -> bool;

    fn has_management_token_reader(&self) -> bool;

    fn has_management_token_writer(&self) -> bool;

    fn has_pool_score_reader(&self) -> bool;

    fn has_pool_score_writer(&self) -> bool;

    fn has_provider_catalog_reader(&self) -> bool;

    fn has_provider_catalog_writer(&self) -> bool;

    fn has_proxy_node_reader(&self) -> bool;

    fn has_proxy_node_writer(&self) -> bool;

    fn has_request_candidate_reader(&self) -> bool;

    fn has_request_candidate_writer(&self) -> bool;

    fn has_routing_group_reader(&self) -> bool;

    fn has_routing_group_writer(&self) -> bool;

    fn has_system_config_store(&self) -> bool;

    fn has_usage_reader(&self) -> bool;

    fn has_user_reader(&self) -> bool;

    fn has_wallet_reader(&self) -> bool;

    fn has_wallet_writer(&self) -> bool;

    fn import_admin_system_usage_aggregates<'a>(
        &'a self,
        snapshot: &'a AdminSystemUsageAggregateSnapshot,
        user_id_map: &'a BTreeMap<String, String>,
        api_key_id_map: &'a BTreeMap<String, String>,
        mode: AdminSystemUsageAggregateImportMode,
    ) -> impl Future<Output = Result<AdminSystemUsageAggregateImportSummary, DataLayerError>> + Send + 'a;

    fn read_admin_system_stats<'a>(
        &'a self,
    ) -> impl Future<Output = Result<AdminSystemStats, DataLayerError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // global and provider model rows (`state/models.rs`)
    // ---------------------------------------------------------------------
    fn data_list_admin_global_models<'a>(
        &'a self,
        query: &'a AdminGlobalModelListQuery,
    ) -> impl Future<Output = Result<StoredAdminGlobalModelPage, DataLayerError>> + Send + 'a;

    fn data_list_admin_provider_models<'a>(
        &'a self,
        query: &'a AdminProviderModelListQuery,
    ) -> impl Future<Output = Result<Vec<StoredAdminProviderModel>, DataLayerError>> + Send + 'a;

    fn get_admin_global_model_by_id<'a>(
        &'a self,
        global_model_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminGlobalModel>, DataLayerError>> + Send + 'a;

    fn get_admin_global_model_by_name<'a>(
        &'a self,
        model_name: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminGlobalModel>, DataLayerError>> + Send + 'a;

    fn get_admin_provider_model<'a>(
        &'a self,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminProviderModel>, DataLayerError>> + Send + 'a;

    fn list_active_global_model_ids_by_provider_ids<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderActiveGlobalModel>, DataLayerError>> + Send + 'a;

    fn list_admin_provider_available_source_models<'a>(
        &'a self,
        provider_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredAdminProviderModel>, DataLayerError>> + Send + 'a;

    fn list_admin_provider_models_by_global_model_id<'a>(
        &'a self,
        global_model_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredAdminProviderModel>, DataLayerError>> + Send + 'a;

    fn list_provider_model_stats<'a>(
        &'a self,
        provider_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredProviderModelStats>, DataLayerError>> + Send + 'a;

    fn list_public_global_models<'a>(
        &'a self,
        query: &'a PublicGlobalModelQuery,
    ) -> impl Future<Output = Result<StoredPublicGlobalModelPage, DataLayerError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // pool-member scores (`state/pool_scores.rs`)
    // ---------------------------------------------------------------------
    fn get_pool_member_scores_by_ids<'a>(
        &'a self,
        query: &'a GetPoolMemberScoresByIdsQuery,
    ) -> impl Future<Output = Result<Vec<StoredPoolMemberScore>, DataLayerError>> + Send + 'a;

    fn list_pool_member_scores<'a>(
        &'a self,
        query: &'a ListPoolMemberScoresQuery,
    ) -> impl Future<Output = Result<Vec<StoredPoolMemberScore>, DataLayerError>> + Send + 'a;

    fn upsert_pool_member_score<'a>(
        &'a self,
        score: UpsertPoolMemberScore,
    ) -> impl Future<Output = Result<Option<StoredPoolMemberScore>, DataLayerError>> + Send + 'a;

    fn upsert_pool_member_score_with_mode<'a>(
        &'a self,
        score: UpsertPoolMemberScore,
        mode: PoolMemberScoreUpsertMode,
    ) -> impl Future<Output = Result<Option<StoredPoolMemberScore>, DataLayerError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // referral rewards (`state/referrals.rs`)
    // ---------------------------------------------------------------------
    fn referral_order_reversal_summary<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<Output = Result<ReferralReversalSummary, DataLayerError>> + Send + 'a;

    fn referral_refund_preview<'a>(
        &'a self,
        order_id: &'a str,
        amount: f64,
    ) -> impl Future<Output = Result<Vec<ReferralRefundPreview>, DataLayerError>> + Send + 'a;

    fn reverse_referral_rewards_for_order<'a>(
        &'a self,
        order_id: &'a str,
        amount_usd: f64,
    ) -> impl Future<Output = Result<Vec<ReferralRewardRecord>, DataLayerError>> + Send + 'a;

    fn settle_paid_order_referral_rewards<'a>(
        &'a self,
        order_id: &'a str,
    ) -> impl Future<Output = Result<Vec<ReferralRewardRecord>, DataLayerError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // routing groups and bindings (`state/routing_profiles.rs`)
    // ---------------------------------------------------------------------
    fn create_routing_group_binding<'a>(
        &'a self,
        record: CreateRoutingGroupBindingRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroupBinding>, DataLayerError>> + Send + 'a;

    fn create_routing_group_version<'a>(
        &'a self,
        record: CreateRoutingGroupVersionRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroupVersion>, DataLayerError>> + Send + 'a;

    fn data_create_routing_group<'a>(
        &'a self,
        record: CreateRoutingGroupRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroup>, DataLayerError>> + Send + 'a;

    fn data_find_routing_group<'a>(
        &'a self,
        lookup: RoutingGroupLookupKey<'a>,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroup>, DataLayerError>> + Send + 'a;

    fn delete_routing_group<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn delete_routing_group_binding<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn list_routing_group_bindings<'a>(
        &'a self,
        query: &'a RoutingGroupBindingQuery,
    ) -> impl Future<Output = Result<Vec<StoredRoutingGroupBinding>, DataLayerError>> + Send + 'a;

    fn list_routing_group_versions<'a>(
        &'a self,
        group_id: &'a str,
    ) -> impl Future<Output = Result<Vec<StoredRoutingGroupVersion>, DataLayerError>> + Send + 'a;

    fn list_routing_groups<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredRoutingGroup>, DataLayerError>> + Send + 'a;

    fn update_routing_group_binding<'a>(
        &'a self,
        id: &'a str,
        patch: UpdateRoutingGroupBindingRecord,
    ) -> impl Future<Output = Result<Option<StoredRoutingGroupBinding>, DataLayerError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // usage, monitoring, background tasks and system rows (`state/runtime.rs`)
    // ---------------------------------------------------------------------
    fn aggregate_usage_audits<'a>(
        &'a self,
        query: &'a UsageAuditAggregationQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageAuditAggregation>, DataLayerError>> + Send + 'a;

    fn compare_and_swap_payment_gateway_config<'a>(
        &'a self,
        input: &'a PaymentGatewayConfigCasWriteInput,
    ) -> impl Future<
        Output = Result<AdminBillingMutationOutcome<PaymentGatewayConfigRecord>, DataLayerError>,
    > + Send
           + 'a;

    fn count_export_users<'a>(
        &'a self,
        query: &'a UserExportListQuery,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a;

    fn count_monitoring_usage_errors<'a>(
        &'a self,
        query: &'a UsageMonitoringErrorCountQuery,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a;

    fn count_usage_audits<'a>(
        &'a self,
        query: &'a UsageAuditListQuery,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a;

    fn count_usage_audits_by_keyword_search<'a>(
        &'a self,
        query: &'a UsageAuditKeywordSearchQuery,
    ) -> impl Future<Output = Result<u64, DataLayerError>> + Send + 'a;

    fn create_admin_redeem_code_batch<'a>(
        &'a self,
        input: CreateAdminRedeemCodeBatchInput,
    ) -> impl Future<Output = Result<Option<CreateAdminRedeemCodeBatchResult>, DataLayerError>> + Send + 'a;

    fn create_billing_plan<'a>(
        &'a self,
        input: &'a BillingPlanWriteInput,
    ) -> impl Future<Output = Result<AdminBillingMutationOutcome<BillingPlanRecord>, DataLayerError>>
           + Send
           + 'a;

    fn create_plan_purchase_order<'a>(
        &'a self,
        input: CreatePlanPurchaseOrderInput,
    ) -> impl Future<Output = Result<Option<CreatePlanPurchaseOrderOutcome>, DataLayerError>> + Send + 'a;

    fn create_provider_expense<'a>(
        &'a self,
        input: &'a ProviderExpenseInput,
    ) -> impl Future<
        Output = Result<AdminBillingMutationOutcome<ProviderExpenseRecord>, DataLayerError>,
    > + Send
           + 'a;

    fn data_find_background_task_run<'a>(
        &'a self,
        run_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredBackgroundTaskRun>, DataLayerError>> + Send + 'a;

    fn data_list_non_admin_export_users<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredUserExportRow>, DataLayerError>> + Send + 'a;

    fn data_list_users_by_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserSummary>, DataLayerError>> + Send + 'a;

    fn data_read_user_feature_settings<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<Value>, DataLayerError>> + Send + 'a;

    fn delete_admin_redeem_code_batch<'a>(
        &'a self,
        input: DeleteAdminRedeemCodeBatchInput,
    ) -> impl Future<
        Output = Result<Option<WalletMutationOutcome<StoredAdminRedeemCodeBatch>>, DataLayerError>,
    > + Send
           + 'a;

    fn delete_billing_plan<'a>(
        &'a self,
        plan_id: &'a str,
    ) -> impl Future<Output = Result<AdminBillingMutationOutcome<()>, DataLayerError>> + Send + 'a;

    fn disable_admin_redeem_code<'a>(
        &'a self,
        input: DisableAdminRedeemCodeInput,
    ) -> impl Future<
        Output = Result<Option<WalletMutationOutcome<StoredAdminRedeemCode>>, DataLayerError>,
    > + Send
           + 'a;

    fn disable_admin_redeem_code_batch<'a>(
        &'a self,
        input: DisableAdminRedeemCodeBatchInput,
    ) -> impl Future<
        Output = Result<Option<WalletMutationOutcome<StoredAdminRedeemCodeBatch>>, DataLayerError>,
    > + Send
           + 'a;

    fn find_admin_redeem_code_batch<'a>(
        &'a self,
        batch_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredAdminRedeemCodeBatch>, DataLayerError>> + Send + 'a;

    fn find_billing_plan<'a>(
        &'a self,
        plan_id: &'a str,
    ) -> impl Future<Output = Result<Option<BillingPlanRecord>, DataLayerError>> + Send + 'a;

    fn find_export_user_by_id<'a>(
        &'a self,
        user_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredUserExportRow>, DataLayerError>> + Send + 'a;

    fn find_request_usage_body_by_id<'a>(
        &'a self,
        usage_id: &'a str,
        field: UsageBodyField,
    ) -> impl Future<Output = Result<Option<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a;

    fn find_request_usage_by_id<'a>(
        &'a self,
        usage_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a;

    fn list_admin_redeem_code_batches<'a>(
        &'a self,
        query: &'a AdminRedeemCodeBatchListQuery,
    ) -> impl Future<Output = Result<StoredAdminRedeemCodeBatchPage, DataLayerError>> + Send + 'a;

    fn list_admin_redeem_codes<'a>(
        &'a self,
        query: &'a AdminRedeemCodeListQuery,
    ) -> impl Future<Output = Result<StoredAdminRedeemCodePage, DataLayerError>> + Send + 'a;

    fn list_admin_wallet_ledger<'a>(
        &'a self,
        query: &'a AdminWalletLedgerQuery,
    ) -> impl Future<Output = Result<StoredAdminWalletLedgerPage, DataLayerError>> + Send + 'a;

    fn list_admin_wallets<'a>(
        &'a self,
        query: &'a AdminWalletListQuery,
    ) -> impl Future<Output = Result<StoredAdminWalletListPage, DataLayerError>> + Send + 'a;

    fn list_background_task_events<'a>(
        &'a self,
        run_id: &'a str,
        offset: usize,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoredBackgroundTaskEvent>, DataLayerError>> + Send + 'a;

    fn list_background_task_runs<'a>(
        &'a self,
        query: &'a BackgroundTaskListQuery,
    ) -> impl Future<Output = Result<StoredBackgroundTaskRunPage, DataLayerError>> + Send + 'a;

    fn list_billing_plans<'a>(
        &'a self,
        include_disabled: bool,
    ) -> impl Future<Output = Result<Option<Vec<BillingPlanRecord>>, DataLayerError>> + Send + 'a;

    fn list_export_users<'a>(
        &'a self,
    ) -> impl Future<Output = Result<Vec<StoredUserExportRow>, DataLayerError>> + Send + 'a;

    fn list_export_users_page<'a>(
        &'a self,
        query: &'a UserExportListQuery,
    ) -> impl Future<Output = Result<Vec<StoredUserExportRow>, DataLayerError>> + Send + 'a;

    fn list_monitoring_usage_errors<'a>(
        &'a self,
        query: &'a UsageMonitoringErrorListQuery,
    ) -> impl Future<Output = Result<Vec<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a;

    fn list_provider_expenses<'a>(
        &'a self,
        query: &'a ProviderExpenseQuery,
    ) -> impl Future<Output = Result<Option<ProviderExpensePage>, DataLayerError>> + Send + 'a;

    fn list_request_usage_by_ids<'a>(
        &'a self,
        usage_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a;

    fn list_usage_audits<'a>(
        &'a self,
        query: &'a UsageAuditListQuery,
    ) -> impl Future<Output = Result<Vec<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a;

    fn list_usage_audits_by_keyword_search<'a>(
        &'a self,
        query: &'a UsageAuditKeywordSearchQuery,
    ) -> impl Future<Output = Result<Vec<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a;

    fn list_usage_cache_affinity_intervals<'a>(
        &'a self,
        query: &'a UsageCacheAffinityIntervalQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageCacheAffinityIntervalRow>, DataLayerError>> + Send + 'a;

    fn list_user_auth_by_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUserAuthRecord>, DataLayerError>> + Send + 'a;

    fn list_user_plan_entitlements_with_history<'a>(
        &'a self,
        user_id: &'a str,
        include_inactive: bool,
    ) -> impl Future<Output = Result<Option<Vec<UserPlanEntitlementRecord>>, DataLayerError>> + Send + 'a;

    fn list_wallets_by_api_key_ids<'a>(
        &'a self,
        api_key_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredWalletSnapshot>, DataLayerError>> + Send + 'a;

    fn list_wallets_by_user_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredWalletSnapshot>, DataLayerError>> + Send + 'a;

    fn query_dashboard_analytics<'a>(
        &'a self,
        query: &'a UsageDashboardAnalyticsQuery,
    ) -> impl Future<Output = Result<StoredUsageDashboardAnalytics, DataLayerError>> + Send + 'a;

    fn query_dashboard_summary<'a>(
        &'a self,
        query: &'a UsageDashboardAnalyticsQuery,
    ) -> impl Future<Output = Result<StoredDashboardSummary, DataLayerError>> + Send + 'a;

    fn read_admin_user_behavior_event_counts<'a>(
        &'a self,
        user_id: &'a str,
        cutoff_unix_secs: u64,
    ) -> impl Future<Output = Result<BTreeMap<String, u64>, DataLayerError>> + Send + 'a;

    fn read_decision_trace<'a>(
        &'a self,
        request_id: &'a str,
        attempted_only: bool,
    ) -> impl Future<Output = Result<Option<DecisionTrace>, DataLayerError>> + Send + 'a;

    fn read_request_usage_audit_shallow<'a>(
        &'a self,
        request_id: &'a str,
    ) -> impl Future<Output = Result<Option<StoredRequestUsageAudit>, DataLayerError>> + Send + 'a;

    fn request_cancel_background_task_run<'a>(
        &'a self,
        run_id: &'a str,
        updated_at: u64,
    ) -> impl Future<Output = Result<bool, DataLayerError>> + Send + 'a;

    fn revoke_user_plan_entitlement<'a>(
        &'a self,
        user_id: &'a str,
        entitlement_id: &'a str,
    ) -> impl Future<Output = Result<AdminBillingMutationOutcome<()>, DataLayerError>> + Send + 'a;

    fn set_billing_plan_enabled<'a>(
        &'a self,
        plan_id: &'a str,
        enabled: bool,
    ) -> impl Future<Output = Result<AdminBillingMutationOutcome<BillingPlanRecord>, DataLayerError>>
           + Send
           + 'a;

    fn summarize_background_task_runs<'a>(
        &'a self,
    ) -> impl Future<Output = Result<BackgroundTaskSummary, DataLayerError>> + Send + 'a;

    fn summarize_export_users<'a>(
        &'a self,
    ) -> impl Future<Output = Result<UserExportSummary, DataLayerError>> + Send + 'a;

    fn summarize_provider_usage_since<'a>(
        &'a self,
        provider_id: &'a str,
        since_unix_secs: u64,
    ) -> impl Future<Output = Result<StoredProviderUsageSummary, DataLayerError>> + Send + 'a;

    fn summarize_usage_audits<'a>(
        &'a self,
        query: &'a UsageAuditSummaryQuery,
    ) -> impl Future<Output = Result<StoredUsageAuditSummary, DataLayerError>> + Send + 'a;

    fn summarize_usage_by_provider_api_key_windows<'a>(
        &'a self,
        requests: &'a [ProviderApiKeyWindowUsageRequest],
    ) -> impl Future<Output = Result<Vec<StoredProviderApiKeyWindowUsageSummary>, DataLayerError>>
           + Send
           + 'a;

    fn summarize_usage_cache_affinity_hit_summary<'a>(
        &'a self,
        query: &'a UsageCacheAffinityHitSummaryQuery,
    ) -> impl Future<Output = Result<StoredUsageCacheAffinityHitSummary, DataLayerError>> + Send + 'a;

    fn summarize_usage_cache_hit_summary<'a>(
        &'a self,
        query: &'a UsageCacheHitSummaryQuery,
    ) -> impl Future<Output = Result<StoredUsageCacheHitSummary, DataLayerError>> + Send + 'a;

    fn summarize_usage_cost_savings<'a>(
        &'a self,
        query: &'a UsageCostSavingsSummaryQuery,
    ) -> impl Future<Output = Result<StoredUsageCostSavingsSummary, DataLayerError>> + Send + 'a;

    fn summarize_usage_daily_heatmap<'a>(
        &'a self,
        query: &'a UsageDailyHeatmapQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageDailySummary>, DataLayerError>> + Send + 'a;

    fn summarize_usage_error_distribution<'a>(
        &'a self,
        query: &'a UsageErrorDistributionQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageErrorDistributionRow>, DataLayerError>> + Send + 'a;

    fn summarize_usage_leaderboard<'a>(
        &'a self,
        query: &'a UsageLeaderboardQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageLeaderboardSummary>, DataLayerError>> + Send + 'a;

    fn summarize_usage_performance_percentiles<'a>(
        &'a self,
        query: &'a UsagePerformancePercentilesQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsagePerformancePercentilesRow>, DataLayerError>>
           + Send
           + 'a;

    fn summarize_usage_provider_performance<'a>(
        &'a self,
        query: &'a UsageProviderPerformanceQuery,
    ) -> impl Future<Output = Result<StoredUsageProviderPerformance, DataLayerError>> + Send + 'a;

    fn summarize_usage_time_series<'a>(
        &'a self,
        query: &'a UsageTimeSeriesQuery,
    ) -> impl Future<Output = Result<Vec<StoredUsageTimeSeriesBucket>, DataLayerError>> + Send + 'a;

    fn summarize_usage_totals_by_user_ids<'a>(
        &'a self,
        user_ids: &'a [String],
    ) -> impl Future<Output = Result<Vec<StoredUsageUserTotals>, DataLayerError>> + Send + 'a;

    fn update_admin_wallet_refund_gateway<'a>(
        &'a self,
        input: UpdateAdminWalletRefundGatewayInput,
    ) -> impl Future<
        Output = Result<Option<WalletMutationOutcome<StoredAdminWalletRefund>>, DataLayerError>,
    > + Send
           + 'a;

    fn void_provider_expense<'a>(
        &'a self,
        id: &'a str,
        operator: Option<&'a str>,
    ) -> impl Future<
        Output = Result<AdminBillingMutationOutcome<ProviderExpenseRecord>, DataLayerError>,
    > + Send
           + 'a;

    // ---------------------------------------------------------------------
    // gemini file mappings (`gemini_file_mapping.rs`)
    // ---------------------------------------------------------------------

    /// Record that `file_name` on `key_id` belongs to a Gemini file mapping, then cache the
    /// key id under the file name for the request path.
    ///
    /// One method rather than a data handle plus the runtime handle: the row and the cache
    /// entry only agree when both are written together, and an unnormalizable name or a fence
    /// loss against another owner is not an error.
    fn upsert_gemini_file_mapping_and_cache<'a>(
        &'a self,
        file_name: &'a str,
        key_id: &'a str,
        user_id: Option<&'a str>,
        display_name: Option<&'a str>,
        mime_type: Option<&'a str>,
    ) -> impl Future<Output = Result<(), DataLayerError>> + Send + 'a;

    // ---------------------------------------------------------------------
    // wallet-batch idempotency: app-level, not data-layer
    // ---------------------------------------------------------------------

    /// Look up an admin wallet-batch idempotency record.
    fn get_admin_user_wallet_balance_batch<'a>(
        &'a self,
        admin_user_id: &'a str,
        idempotency_key: &'a str,
        request_fingerprint: &'a str,
    ) -> impl Future<Output = Result<Option<PrepareAdminUserWalletBalanceBatchOutcome>, ContractError>>
           + Send
           + 'a;

    /// Prepare (or replay) an admin wallet-batch idempotency record.
    fn prepare_admin_user_wallet_balance_batch<'a>(
        &'a self,
        input: PrepareAdminUserWalletBalanceBatchInput,
    ) -> impl Future<Output = Result<PrepareAdminUserWalletBalanceBatchOutcome, ContractError>> + Send + 'a;

    /// Record that one user of an admin wallet batch failed.
    fn record_admin_user_wallet_balance_batch_failure<'a>(
        &'a self,
        admin_user_id: &'a str,
        idempotency_key: &'a str,
        user_id: &'a str,
        reason: &'a str,
    ) -> impl Future<Output = Result<AdminUserWalletBalanceBatchUserOutcome, ContractError>> + Send + 'a;

    /// Apply one user's adjustment inside a prepared admin wallet batch.
    fn adjust_admin_user_wallet_balance_batch_user<'a>(
        &'a self,
        input: AdjustWalletBalanceInBatchInput,
    ) -> impl Future<Output = Result<AdminUserWalletBalanceBatchUserOutcome, ContractError>> + Send + 'a;
}
