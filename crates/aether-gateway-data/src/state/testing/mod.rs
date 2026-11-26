use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use aether_data_contracts::repository::candidates::RequestCandidateRepository;
use aether_data_contracts::repository::pool_scores::PoolMemberScoreRepository;
use aether_data_contracts::repository::quota::ProviderQuotaRepository;
use aether_data_contracts::repository::routing_profiles::{
    StoredRoutingGroup, StoredRoutingGroupBinding, StoredRoutingGroupVersion,
};
use aether_data_contracts::repository::usage::UsageRepository;
use aether_data_memory::routing_profiles::InMemoryRoutingGroupRepository;
use aether_routing_core::RoutingGroupConfig;

use super::{
    AnnouncementReadRepository, AnnouncementWriteRepository, AuthApiKeyReadRepository,
    AuthApiKeyWriteRepository, AuthModuleReadRepository, AuthModuleWriteRepository,
    BackgroundTaskReadRepository, BackgroundTaskWriteRepository, BillingReadRepository,
    GatewayDataConfig, GatewayDataState, GeminiFileMappingReadRepository,
    GeminiFileMappingWriteRepository, GlobalModelReadRepository, GlobalModelWriteRepository,
    ManagementTokenReadRepository, ManagementTokenWriteRepository,
    MinimalCandidateSelectionReadRepository, OAuthProviderReadRepository,
    OAuthProviderWriteRepository, PoolMemberScoreWriteRepository, PoolScoreReadRepository,
    ProviderCatalogReadRepository, ProviderCatalogWriteRepository, ProviderQuotaReadRepository,
    ProviderQuotaWriteRepository, ProxyNodeReadRepository, ProxyNodeWriteRepository,
    RequestCandidateReadRepository, RequestCandidateWriteRepository, RoutingGroupReadRepository,
    RoutingGroupWriteRepository, SettlementWriteRepository, StoredSystemConfigEntry,
    StoredUserPreferenceRecord, UsageReadRepository, UsageWriteRepository, UserReadRepository,
    WalletReadRepository, WalletWriteRepository,
};

mod announcements;

impl GatewayDataState {
    pub fn with_user_preferences_for_tests(
        mut self,
        preferences: impl IntoIterator<Item = StoredUserPreferenceRecord>,
    ) -> Self {
        self.user_preferences = Some(Arc::new(RwLock::new(
            preferences
                .into_iter()
                .map(|record| (record.user_id.clone(), record))
                .collect(),
        )));
        self
    }

    pub fn with_request_candidate_reader_for_tests(
        repository: Arc<dyn RequestCandidateReadRepository>,
    ) -> Self {
        Self {
            request_candidate_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_request_candidate_repository_for_tests<T>(repository: Arc<T>) -> Self
    where
        T: RequestCandidateRepository + 'static,
    {
        let request_candidate_reader: Arc<dyn RequestCandidateReadRepository> = repository.clone();
        let request_candidate_writer: Arc<dyn RequestCandidateWriteRepository> = repository;

        Self {
            request_candidate_reader: Some(request_candidate_reader),
            request_candidate_writer: Some(request_candidate_writer),
            ..Self::default()
        }
    }

    pub fn with_provider_catalog_reader_for_tests(
        repository: Arc<dyn ProviderCatalogReadRepository>,
    ) -> Self {
        GatewayDataStateFixture::new()
            .with_provider_catalog_reader(repository)
            .build()
    }

    pub fn with_provider_catalog_reader(
        mut self,
        repository: Arc<dyn ProviderCatalogReadRepository>,
    ) -> Self {
        self.provider_catalog_reader = Some(repository);
        self
    }

    pub fn with_cached_provider_catalog_reader_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: ProviderCatalogReadRepository + 'static,
    {
        let inner: Arc<dyn ProviderCatalogReadRepository> = repository;
        self.provider_catalog_reader = Some(Arc::new(
            super::provider_catalog_cache::CachedProviderCatalogReadRepository::new(inner),
        ));
        self
    }

    pub fn with_request_candidate_reader(
        mut self,
        repository: Arc<dyn RequestCandidateReadRepository>,
    ) -> Self {
        self.request_candidate_reader = Some(repository);
        self
    }

    pub fn with_settlement_writer_for_tests(
        mut self,
        repository: Arc<dyn SettlementWriteRepository>,
    ) -> Self {
        self.settlement_writer = Some(repository);
        self
    }

    pub fn with_encryption_key_for_tests(mut self, encryption_key: impl Into<String>) -> Self {
        self.config = self.config.with_encryption_key(encryption_key);
        if self.system_config_values.is_none() {
            self.system_config_values = Some(Arc::new(RwLock::new(BTreeMap::new())));
        }
        self
    }

    pub fn with_system_config_values_for_tests<I>(mut self, entries: I) -> Self
    where
        I: IntoIterator<Item = (String, serde_json::Value)>,
    {
        let now = chrono::Utc::now();
        let values = entries
            .into_iter()
            .map(|(key, value)| {
                let entry = StoredSystemConfigEntry {
                    key: key.clone(),
                    value,
                    description: None,
                    updated_at: Some(now),
                };
                (key, entry)
            })
            .collect();
        self.system_config_values = Some(Arc::new(RwLock::new(values)));
        self
    }

    pub fn with_background_task_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: BackgroundTaskReadRepository + BackgroundTaskWriteRepository + 'static,
    {
        let background_task_reader: Arc<dyn BackgroundTaskReadRepository> = repository.clone();
        let background_task_writer: Arc<dyn BackgroundTaskWriteRepository> = repository;
        self.background_task_reader = Some(background_task_reader);
        self.background_task_writer = Some(background_task_writer);
        self
    }

    pub fn with_global_model_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: GlobalModelReadRepository + GlobalModelWriteRepository + 'static,
    {
        let global_model_reader: Arc<dyn GlobalModelReadRepository> = repository.clone();
        let global_model_writer: Arc<dyn GlobalModelWriteRepository> = repository;
        self.global_model_reader = Some(global_model_reader);
        self.global_model_writer = Some(global_model_writer);
        self
    }

    pub fn with_global_model_reader(
        mut self,
        repository: Arc<dyn GlobalModelReadRepository>,
    ) -> Self {
        self.global_model_reader = Some(repository);
        self
    }

    pub fn with_provider_catalog_repository_for_tests<T>(repository: Arc<T>) -> Self
    where
        T: ProviderCatalogReadRepository + ProviderCatalogWriteRepository + 'static,
    {
        let provider_catalog_reader: Arc<dyn ProviderCatalogReadRepository> = repository.clone();
        let provider_catalog_writer: Arc<dyn ProviderCatalogWriteRepository> = repository;
        Self {
            provider_catalog_reader: Some(provider_catalog_reader),
            provider_catalog_writer: Some(provider_catalog_writer),
            ..Self::default()
        }
    }

    pub fn attach_provider_catalog_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: ProviderCatalogReadRepository + ProviderCatalogWriteRepository + 'static,
    {
        let provider_catalog_reader: Arc<dyn ProviderCatalogReadRepository> = repository.clone();
        let provider_catalog_writer: Arc<dyn ProviderCatalogWriteRepository> = repository;
        self.provider_catalog_reader = Some(provider_catalog_reader);
        self.provider_catalog_writer = Some(provider_catalog_writer);
        self
    }

    pub fn with_pool_score_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: PoolMemberScoreRepository + 'static,
    {
        let pool_score_reader: Arc<dyn PoolScoreReadRepository> = repository.clone();
        let pool_score_writer: Arc<dyn PoolMemberScoreWriteRepository> = repository;
        self.pool_score_reader = Some(pool_score_reader);
        self.pool_score_writer = Some(pool_score_writer);
        self
    }

    pub fn with_provider_catalog_and_request_candidate_reader_for_tests(
        provider_catalog_repository: Arc<dyn ProviderCatalogReadRepository>,
        request_candidate_repository: Arc<dyn RequestCandidateReadRepository>,
    ) -> Self {
        Self {
            request_candidate_reader: Some(request_candidate_repository),
            provider_catalog_reader: Some(provider_catalog_repository),
            ..Self::default()
        }
    }

    pub fn with_provider_catalog_global_model_and_quota_readers_for_tests<T>(
        provider_catalog_repository: Arc<dyn ProviderCatalogReadRepository>,
        global_model_repository: Arc<dyn GlobalModelReadRepository>,
        provider_quota_repository: Arc<T>,
    ) -> Self
    where
        T: ProviderQuotaRepository + 'static,
    {
        let provider_quota_reader: Arc<dyn ProviderQuotaReadRepository> =
            provider_quota_repository.clone();
        let provider_quota_writer: Arc<dyn ProviderQuotaWriteRepository> =
            provider_quota_repository;
        Self {
            global_model_reader: Some(global_model_repository),
            provider_catalog_reader: Some(provider_catalog_repository),
            provider_quota_reader: Some(provider_quota_reader),
            provider_quota_writer: Some(provider_quota_writer),
            ..Self::default()
        }
    }

    pub fn with_global_model_reader_for_tests(
        repository: Arc<dyn GlobalModelReadRepository>,
    ) -> Self {
        Self {
            global_model_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_provider_catalog_and_minimal_candidate_selection_for_tests(
        provider_catalog_repository: Arc<dyn ProviderCatalogReadRepository>,
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
    ) -> Self {
        Self {
            minimal_candidate_selection_reader: Some(candidate_selection_repository),
            provider_catalog_reader: Some(provider_catalog_repository),
            ..Self::default()
        }
    }

    pub fn with_request_candidate_and_usage_repository_for_tests<T, U>(
        request_candidate_repository: Arc<T>,
        usage_repository: Arc<U>,
    ) -> Self
    where
        T: RequestCandidateRepository + 'static,
        U: UsageRepository + 'static,
    {
        let request_candidate_reader: Arc<dyn RequestCandidateReadRepository> =
            request_candidate_repository.clone();
        let request_candidate_writer: Arc<dyn RequestCandidateWriteRepository> =
            request_candidate_repository;
        let usage_reader: Arc<dyn UsageReadRepository> = usage_repository.clone();
        let usage_writer: Arc<dyn UsageWriteRepository> = usage_repository;

        Self {
            request_candidate_reader: Some(request_candidate_reader),
            request_candidate_writer: Some(request_candidate_writer),
            usage_reader: Some(usage_reader),
            usage_writer: Some(usage_writer),
            ..Self::default()
        }
    }

    pub fn with_request_candidate_and_gemini_file_mapping_repository_for_tests<T, U>(
        request_candidate_repository: Arc<T>,
        gemini_file_mapping_repository: Arc<U>,
    ) -> Self
    where
        T: RequestCandidateRepository + 'static,
        U: aether_data_contracts::repository::gemini_file_mappings::GeminiFileMappingRepository
            + 'static,
    {
        let request_candidate_reader: Arc<dyn RequestCandidateReadRepository> =
            request_candidate_repository.clone();
        let request_candidate_writer: Arc<dyn RequestCandidateWriteRepository> =
            request_candidate_repository;
        let gemini_file_mapping_reader: Arc<dyn GeminiFileMappingReadRepository> =
            gemini_file_mapping_repository.clone();
        let gemini_file_mapping_writer: Arc<dyn GeminiFileMappingWriteRepository> =
            gemini_file_mapping_repository;

        Self {
            gemini_file_mapping_reader: Some(gemini_file_mapping_reader),
            gemini_file_mapping_writer: Some(gemini_file_mapping_writer),
            request_candidate_reader: Some(request_candidate_reader),
            request_candidate_writer: Some(request_candidate_writer),
            ..Self::default()
        }
    }

    pub fn with_usage_reader_for_tests(repository: Arc<dyn UsageReadRepository>) -> Self {
        Self {
            usage_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_user_reader(mut self, repository: Arc<dyn UserReadRepository>) -> Self {
        self.user_reader = Some(repository);
        self
    }

    /// Attach a wallet repository to an already-composed fixture.
    ///
    /// The static constructors return states that own only the repositories
    /// they name; scenarios that keep e.g. a management-token repository need
    /// a chained setter to add the wallet capability the route requires.
    pub fn with_wallet_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::wallet::WalletRepository + 'static,
    {
        let wallet_reader: Arc<dyn WalletReadRepository> = repository.clone();
        let wallet_writer: Arc<dyn WalletWriteRepository> = repository;
        self.wallet_reader = Some(wallet_reader);
        self.wallet_writer = Some(wallet_writer);
        self
    }

    pub fn with_routing_group_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: RoutingGroupReadRepository + RoutingGroupWriteRepository + 'static,
    {
        self.routing_group_reader = Some(repository.clone());
        self.routing_group_writer = Some(repository);
        self
    }

    pub fn with_system_default_routing_group_for_tests(self) -> Self {
        let now = chrono::DateTime::<chrono::Utc>::UNIX_EPOCH;
        let repository = Arc::new(InMemoryRoutingGroupRepository::seed(
            [StoredRoutingGroup {
                id: "system-default".to_string(),
                name: "system-default".to_string(),
                description: Some("test system default routing strategy".to_string()),
                enabled: true,
                is_system_default: true,
                sort_order: 0,
                config_json: serde_json::to_value(RoutingGroupConfig::default())
                    .expect("default routing config should serialize"),
                version: 1,
                created_at: now,
                updated_at: now,
            }],
            std::iter::empty::<StoredRoutingGroupBinding>(),
            std::iter::empty::<StoredRoutingGroupVersion>(),
        ));
        self.with_routing_group_repository_for_tests(repository)
    }

    pub fn with_auth_api_key_reader(
        mut self,
        repository: Arc<dyn AuthApiKeyReadRepository>,
    ) -> Self {
        self.auth_api_key_reader = Some(repository);
        self
    }

    pub fn with_user_reader_for_tests(repository: Arc<dyn UserReadRepository>) -> Self {
        Self {
            user_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_user_and_wallet_for_tests<T>(
        user_repository: Arc<dyn UserReadRepository>,
        wallet_repository: Arc<T>,
    ) -> Self
    where
        T: aether_data_contracts::repository::wallet::WalletRepository + 'static,
    {
        let wallet_reader: Arc<dyn WalletReadRepository> = wallet_repository.clone();
        let wallet_writer: Arc<dyn WalletWriteRepository> = wallet_repository;
        let mut state = Self {
            user_reader: Some(user_repository),
            wallet_reader: Some(wallet_reader),
            wallet_writer: Some(wallet_writer),
            ..Self::default()
        };
        // The fixture carries no referral rows at all. Refund routes gate
        // payment-order-linked refunds on the referral-risk read model before
        // the wallet mutation; an in-memory user+wallet fixture must model an
        // empty risk model (preview/reversal answer "no rewards") instead of an
        // unavailable one, or those routes return 503 and never reach the
        // wallet repository the scenario is about.
        state.referral_risk_empty_fixture = true;
        state
    }

    /// User+wallet fixture that also keeps a concrete wallet-repository handle.
    ///
    /// Refund scenarios install a user reader and a wallet repository, then
    /// seed refund/payment-order rows. Those rows live inside the repository
    /// instance, so the fixture has to retain it to seed after installation.
    /// The empty referral-risk model matches [`Self::with_user_and_wallet_for_tests`].
    pub fn with_user_wallet_and_referral_risk_for_tests(
        user_repository: Arc<dyn UserReadRepository>,
        wallet_repository: Arc<aether_data_memory::wallet::InMemoryWalletRepository>,
    ) -> Self {
        let wallet_reader: Arc<dyn WalletReadRepository> = wallet_repository.clone();
        let wallet_writer: Arc<dyn WalletWriteRepository> = wallet_repository.clone();
        Self {
            user_reader: Some(user_repository),
            wallet_reader: Some(wallet_reader),
            wallet_writer: Some(wallet_writer),
            wallet_fixture_repository: Some(wallet_repository),
            referral_risk_empty_fixture: true,
            ..Self::default()
        }
    }

    /// Mark the fixture as carrying an empty referral-risk read model.
    ///
    /// See [`Self::with_user_and_wallet_for_tests`]; this setter exists for
    /// fixtures composed from other repository permutations.
    pub fn with_empty_referral_risk_backend_for_tests(mut self) -> Self {
        self.referral_risk_empty_fixture = true;
        self
    }

    /// Seed admin wallet-refund rows into the fixture's shared wallet repository.
    ///
    /// A state that does not retain a concrete in-memory wallet repository
    /// (and therefore has no refund table to seed) is returned unchanged.
    pub fn with_admin_wallet_refunds_for_tests<I>(self, refunds: I) -> Self
    where
        I: IntoIterator<Item = aether_data_contracts::repository::wallet::AdminWalletRefundRecord>,
    {
        if let Some(repository) = self.wallet_fixture_repository.as_ref() {
            repository.seed_admin_wallet_refunds_for_tests(refunds);
        }
        self
    }

    /// Seed admin payment-order rows into the fixture's shared wallet repository.
    pub fn with_admin_wallet_payment_orders_for_tests<I>(self, orders: I) -> Self
    where
        I: IntoIterator<
            Item = aether_data_contracts::repository::wallet::AdminWalletPaymentOrderRecord,
        >,
    {
        if let Some(repository) = self.wallet_fixture_repository.as_ref() {
            repository.seed_admin_wallet_payment_orders_for_tests(orders);
        }
        self
    }

    pub fn with_user_billing_and_wallet_for_tests<T>(
        user_repository: Arc<dyn UserReadRepository>,
        billing_repository: Arc<dyn BillingReadRepository>,
        wallet_repository: Arc<T>,
    ) -> Self
    where
        T: aether_data_contracts::repository::wallet::WalletRepository + 'static,
    {
        let wallet_reader: Arc<dyn WalletReadRepository> = wallet_repository.clone();
        let wallet_writer: Arc<dyn WalletWriteRepository> = wallet_repository;
        Self {
            billing_reader: Some(billing_repository),
            user_reader: Some(user_repository),
            wallet_reader: Some(wallet_reader),
            wallet_writer: Some(wallet_writer),
            ..Self::default()
        }
    }

    pub fn with_user_wallet_and_usage_for_tests<TUsage, TWallet>(
        user_repository: Arc<dyn UserReadRepository>,
        wallet_repository: Arc<TWallet>,
        usage_repository: Arc<TUsage>,
    ) -> Self
    where
        TUsage: UsageRepository + 'static,
        TWallet: aether_data_contracts::repository::wallet::WalletRepository + 'static,
    {
        let wallet_reader: Arc<dyn WalletReadRepository> = wallet_repository.clone();
        let wallet_writer: Arc<dyn WalletWriteRepository> = wallet_repository;
        let usage_reader: Arc<dyn UsageReadRepository> = usage_repository.clone();
        let usage_writer: Arc<dyn UsageWriteRepository> = usage_repository;

        Self {
            usage_reader: Some(usage_reader),
            usage_writer: Some(usage_writer),
            user_reader: Some(user_repository),
            wallet_reader: Some(wallet_reader),
            wallet_writer: Some(wallet_writer),
            ..Self::default()
        }
    }

    pub fn with_announcement_user_and_wallet_for_tests<T, U>(
        announcement_repository: Arc<T>,
        user_repository: Arc<dyn UserReadRepository>,
        wallet_repository: Arc<U>,
    ) -> Self
    where
        T: AnnouncementReadRepository + AnnouncementWriteRepository + 'static,
        U: aether_data_contracts::repository::wallet::WalletRepository + 'static,
    {
        let announcement_reader: Arc<dyn AnnouncementReadRepository> =
            announcement_repository.clone();
        let announcement_writer: Arc<dyn AnnouncementWriteRepository> = announcement_repository;
        let wallet_reader: Arc<dyn WalletReadRepository> = wallet_repository.clone();
        let wallet_writer: Arc<dyn WalletWriteRepository> = wallet_repository;

        Self {
            announcement_reader: Some(announcement_reader),
            announcement_writer: Some(announcement_writer),
            user_reader: Some(user_repository),
            wallet_reader: Some(wallet_reader),
            wallet_writer: Some(wallet_writer),
            ..Self::default()
        }
    }

    pub fn with_provider_catalog_and_usage_reader_for_tests<T, U>(
        provider_catalog_repository: Arc<T>,
        usage_repository: Arc<U>,
    ) -> Self
    where
        T: ProviderCatalogReadRepository + ProviderCatalogWriteRepository + 'static,
        U: UsageReadRepository + 'static,
    {
        let provider_catalog_reader: Arc<dyn ProviderCatalogReadRepository> =
            provider_catalog_repository.clone();
        let provider_catalog_writer: Arc<dyn ProviderCatalogWriteRepository> =
            provider_catalog_repository;
        let usage_reader: Arc<dyn UsageReadRepository> = usage_repository;

        Self {
            provider_catalog_reader: Some(provider_catalog_reader),
            provider_catalog_writer: Some(provider_catalog_writer),
            usage_reader: Some(usage_reader),
            ..Self::default()
        }
    }

    /// Installs an audit-log writer on a fixture state.
    pub fn with_audit_log_writer_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::audit::AuditLogWriteRepository + 'static,
    {
        self.audit_log_writer = Some(repository);
        self
    }

    pub fn with_auth_api_key_reader_for_tests(
        repository: Arc<dyn AuthApiKeyReadRepository>,
    ) -> Self {
        Self {
            auth_api_key_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_auth_module_reader_for_tests(
        repository: Arc<dyn AuthModuleReadRepository>,
    ) -> Self {
        Self {
            auth_module_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_auth_module_repository_for_tests<T>(repository: Arc<T>) -> Self
    where
        T: AuthModuleReadRepository + AuthModuleWriteRepository + 'static,
    {
        let auth_module_reader: Arc<dyn AuthModuleReadRepository> = repository.clone();
        let auth_module_writer: Arc<dyn AuthModuleWriteRepository> = repository;
        Self {
            auth_module_reader: Some(auth_module_reader),
            auth_module_writer: Some(auth_module_writer),
            ..Self::default()
        }
    }

    pub fn attach_auth_module_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: AuthModuleReadRepository + AuthModuleWriteRepository + 'static,
    {
        let auth_module_reader: Arc<dyn AuthModuleReadRepository> = repository.clone();
        let auth_module_writer: Arc<dyn AuthModuleWriteRepository> = repository;
        self.auth_module_reader = Some(auth_module_reader);
        self.auth_module_writer = Some(auth_module_writer);
        self
    }

    pub fn with_management_token_repository_for_tests<T>(repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::management_tokens::ManagementTokenReadRepository
            + aether_data_contracts::repository::management_tokens::ManagementTokenWriteRepository
            + 'static,
    {
        let management_token_reader: Arc<dyn ManagementTokenReadRepository> = repository.clone();
        let management_token_writer: Arc<dyn ManagementTokenWriteRepository> = repository;
        Self {
            management_token_reader: Some(management_token_reader),
            management_token_writer: Some(management_token_writer),
            ..Self::default()
        }
    }

    pub fn with_management_token_reader_for_tests(
        repository: Arc<dyn ManagementTokenReadRepository>,
    ) -> Self {
        Self {
            management_token_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_oauth_provider_repository_for_tests<T>(repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::oauth_providers::OAuthProviderReadRepository
            + aether_data_contracts::repository::oauth_providers::OAuthProviderWriteRepository
            + 'static,
    {
        let oauth_provider_reader: Arc<dyn OAuthProviderReadRepository> = repository.clone();
        let oauth_provider_writer: Arc<dyn OAuthProviderWriteRepository> = repository;
        Self {
            oauth_provider_reader: Some(oauth_provider_reader),
            oauth_provider_writer: Some(oauth_provider_writer),
            ..Self::default()
        }
    }

    pub fn attach_oauth_provider_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::oauth_providers::OAuthProviderReadRepository
            + aether_data_contracts::repository::oauth_providers::OAuthProviderWriteRepository
            + 'static,
    {
        let oauth_provider_reader: Arc<dyn OAuthProviderReadRepository> = repository.clone();
        let oauth_provider_writer: Arc<dyn OAuthProviderWriteRepository> = repository;
        self.oauth_provider_reader = Some(oauth_provider_reader);
        self.oauth_provider_writer = Some(oauth_provider_writer);
        self
    }

    pub fn with_proxy_node_repository_for_tests<T>(repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::proxy_nodes::ProxyNodeReadRepository
            + aether_data_contracts::repository::proxy_nodes::ProxyNodeWriteRepository
            + 'static,
    {
        let proxy_node_reader: Arc<dyn ProxyNodeReadRepository> = repository.clone();
        let proxy_node_writer: Arc<dyn ProxyNodeWriteRepository> = repository;
        Self {
            proxy_node_reader: Some(proxy_node_reader),
            proxy_node_writer: Some(proxy_node_writer),
            ..Self::default()
        }
    }

    pub fn attach_proxy_node_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::proxy_nodes::ProxyNodeReadRepository
            + aether_data_contracts::repository::proxy_nodes::ProxyNodeWriteRepository
            + 'static,
    {
        let proxy_node_reader: Arc<dyn ProxyNodeReadRepository> = repository.clone();
        let proxy_node_writer: Arc<dyn ProxyNodeWriteRepository> = repository;
        self.proxy_node_reader = Some(proxy_node_reader);
        self.proxy_node_writer = Some(proxy_node_writer);
        self
    }

    pub fn with_auth_api_key_repository_for_tests<T>(repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::auth::AuthRepository + 'static,
    {
        GatewayDataStateFixture::new()
            .with_auth_api_key_repository(repository)
            .build()
    }

    pub fn attach_auth_api_key_repository_for_tests<T>(mut self, repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::auth::AuthRepository + 'static,
    {
        let auth_api_key_reader: Arc<dyn AuthApiKeyReadRepository> = repository.clone();
        let auth_api_key_writer: Arc<dyn AuthApiKeyWriteRepository> = repository;
        self.auth_api_key_reader = Some(auth_api_key_reader);
        self.auth_api_key_writer = Some(auth_api_key_writer);
        self
    }

    pub fn with_decision_trace_readers_for_tests(
        request_candidate_repository: Arc<dyn RequestCandidateReadRepository>,
        provider_catalog_repository: Arc<dyn ProviderCatalogReadRepository>,
    ) -> Self {
        Self {
            request_candidate_reader: Some(request_candidate_repository),
            provider_catalog_reader: Some(provider_catalog_repository),
            ..Self::default()
        }
    }

    pub fn with_provider_transport_reader_for_tests(
        repository: Arc<dyn ProviderCatalogReadRepository>,
        encryption_key: impl Into<String>,
    ) -> Self {
        Self {
            config: GatewayDataConfig::disabled().with_encryption_key(encryption_key),
            provider_catalog_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_request_audit_readers_for_tests(
        auth_api_key_repository: Arc<dyn AuthApiKeyReadRepository>,
        request_candidate_repository: Arc<dyn RequestCandidateReadRepository>,
        provider_catalog_repository: Arc<dyn ProviderCatalogReadRepository>,
        usage_repository: Arc<dyn UsageReadRepository>,
    ) -> Self {
        Self {
            auth_api_key_reader: Some(auth_api_key_repository),
            request_candidate_reader: Some(request_candidate_repository),
            provider_catalog_reader: Some(provider_catalog_repository),
            usage_reader: Some(usage_repository),
            ..Self::default()
        }
    }

    pub fn with_minimal_candidate_selection_reader_for_tests(
        repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
    ) -> Self {
        Self {
            minimal_candidate_selection_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_minimal_candidate_selection_and_billing_for_tests(
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
        billing_repository: Arc<dyn BillingReadRepository>,
    ) -> Self {
        Self {
            billing_reader: Some(billing_repository),
            minimal_candidate_selection_reader: Some(candidate_selection_repository),
            ..Self::default()
        }
    }

    pub fn with_minimal_candidate_selection_and_auth_for_tests(
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
        auth_api_key_repository: Arc<dyn AuthApiKeyReadRepository>,
    ) -> Self {
        Self {
            auth_api_key_reader: Some(auth_api_key_repository),
            minimal_candidate_selection_reader: Some(candidate_selection_repository),
            ..Self::default()
        }
    }

    pub fn with_candidate_selection_and_quota_for_tests<T>(
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
        provider_quota_repository: Arc<T>,
    ) -> Self
    where
        T: ProviderQuotaRepository + 'static,
    {
        let provider_quota_reader: Arc<dyn ProviderQuotaReadRepository> =
            provider_quota_repository.clone();
        let provider_quota_writer: Arc<dyn ProviderQuotaWriteRepository> =
            provider_quota_repository;

        Self {
            minimal_candidate_selection_reader: Some(candidate_selection_repository),
            provider_quota_reader: Some(provider_quota_reader),
            provider_quota_writer: Some(provider_quota_writer),
            ..Self::default()
        }
    }

    pub fn with_candidate_selection_quota_and_request_candidates_for_tests<T>(
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
        provider_quota_repository: Arc<T>,
        request_candidate_repository: Arc<dyn RequestCandidateReadRepository>,
    ) -> Self
    where
        T: ProviderQuotaRepository + 'static,
    {
        let provider_quota_reader: Arc<dyn ProviderQuotaReadRepository> =
            provider_quota_repository.clone();
        let provider_quota_writer: Arc<dyn ProviderQuotaWriteRepository> =
            provider_quota_repository;

        Self {
            minimal_candidate_selection_reader: Some(candidate_selection_repository),
            request_candidate_reader: Some(request_candidate_repository),
            provider_quota_reader: Some(provider_quota_reader),
            provider_quota_writer: Some(provider_quota_writer),
            ..Self::default()
        }
    }

    pub fn with_candidate_selection_provider_catalog_quota_and_request_candidates_for_tests<T>(
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
        provider_catalog_repository: Arc<dyn ProviderCatalogReadRepository>,
        provider_quota_repository: Arc<T>,
        request_candidate_repository: Arc<dyn RequestCandidateReadRepository>,
    ) -> Self
    where
        T: ProviderQuotaRepository + 'static,
    {
        let provider_quota_reader: Arc<dyn ProviderQuotaReadRepository> =
            provider_quota_repository.clone();
        let provider_quota_writer: Arc<dyn ProviderQuotaWriteRepository> =
            provider_quota_repository;

        Self {
            minimal_candidate_selection_reader: Some(candidate_selection_repository),
            request_candidate_reader: Some(request_candidate_repository),
            provider_catalog_reader: Some(provider_catalog_repository),
            provider_quota_reader: Some(provider_quota_reader),
            provider_quota_writer: Some(provider_quota_writer),
            ..Self::default()
        }
    }

    pub fn with_auth_candidate_selection_provider_catalog_and_request_candidate_repository_for_tests<
        T,
        U,
    >(
        auth_api_key_repository: Arc<dyn AuthApiKeyReadRepository>,
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
        provider_catalog_repository: Arc<U>,
        request_candidate_repository: Arc<T>,
        encryption_key: impl Into<String>,
    ) -> Self
    where
        T: RequestCandidateRepository + 'static,
        U: ProviderCatalogReadRepository + ProviderCatalogWriteRepository + 'static,
    {
        GatewayDataStateFixture::new()
            .with_encryption_key(encryption_key)
            .with_auth_api_key_reader(auth_api_key_repository)
            .with_candidate_selection_reader(candidate_selection_repository)
            .with_provider_catalog_repository(provider_catalog_repository)
            .with_request_candidate_repository(request_candidate_repository)
            .build()
    }

    pub fn with_auth_candidate_selection_provider_catalog_request_candidate_and_gemini_file_mapping_repositories_for_tests<
        T,
        U,
        V,
    >(
        auth_api_key_repository: Arc<dyn AuthApiKeyReadRepository>,
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
        provider_catalog_repository: Arc<U>,
        request_candidate_repository: Arc<T>,
        gemini_file_mapping_repository: Arc<V>,
        encryption_key: impl Into<String>,
    ) -> Self
    where
        T: RequestCandidateRepository + 'static,
        U: ProviderCatalogReadRepository + ProviderCatalogWriteRepository + 'static,
        V: aether_data_contracts::repository::gemini_file_mappings::GeminiFileMappingRepository
            + 'static,
    {
        GatewayDataStateFixture::new()
            .with_encryption_key(encryption_key)
            .with_auth_api_key_reader(auth_api_key_repository)
            .with_candidate_selection_reader(candidate_selection_repository)
            .with_provider_catalog_repository(provider_catalog_repository)
            .with_request_candidate_repository(request_candidate_repository)
            .with_gemini_file_mapping_repository(gemini_file_mapping_repository)
            .build()
    }

    pub fn with_auth_candidate_selection_provider_catalog_request_candidates_and_usage_for_tests<
        T,
        U,
        V,
    >(
        auth_api_key_repository: Arc<dyn AuthApiKeyReadRepository>,
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
        provider_catalog_repository: Arc<U>,
        request_candidate_repository: Arc<T>,
        usage_repository: Arc<V>,
        encryption_key: impl Into<String>,
    ) -> Self
    where
        T: RequestCandidateRepository + 'static,
        U: ProviderCatalogReadRepository + ProviderCatalogWriteRepository + 'static,
        V: UsageRepository + 'static,
    {
        GatewayDataStateFixture::new()
            .with_encryption_key(encryption_key)
            .with_auth_api_key_reader(auth_api_key_repository)
            .with_candidate_selection_reader(candidate_selection_repository)
            .with_provider_catalog_repository(provider_catalog_repository)
            .with_request_candidate_repository(request_candidate_repository)
            .with_usage_repository(usage_repository)
            .build()
    }

    pub fn with_auth_candidate_selection_provider_catalog_request_candidates_usage_billing_and_wallet_for_tests<
        T,
        U,
        V,
        W,
    >(
        auth_api_key_repository: Arc<dyn AuthApiKeyReadRepository>,
        candidate_selection_repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
        provider_catalog_repository: Arc<U>,
        request_candidate_repository: Arc<T>,
        usage_repository: Arc<V>,
        billing_repository: Arc<dyn BillingReadRepository>,
        wallet_repository: Arc<W>,
        encryption_key: impl Into<String>,
    ) -> Self
    where
        T: RequestCandidateRepository + 'static,
        U: ProviderCatalogReadRepository + ProviderCatalogWriteRepository + 'static,
        V: UsageRepository + 'static,
        W: aether_data_contracts::repository::wallet::WalletRepository + 'static,
    {
        GatewayDataStateFixture::new()
            .with_encryption_key(encryption_key)
            .with_auth_api_key_reader(auth_api_key_repository)
            .with_candidate_selection_reader(candidate_selection_repository)
            .with_provider_catalog_repository(provider_catalog_repository)
            .with_request_candidate_repository(request_candidate_repository)
            .with_usage_repository(usage_repository)
            .with_billing_reader(billing_repository)
            .with_wallet_repository(wallet_repository)
            .build()
    }

    pub fn with_usage_repository_for_tests<T>(repository: Arc<T>) -> Self
    where
        T: UsageRepository + 'static,
    {
        let usage_reader: Arc<dyn UsageReadRepository> = repository.clone();
        let usage_writer: Arc<dyn UsageWriteRepository> = repository;

        Self {
            usage_reader: Some(usage_reader),
            usage_writer: Some(usage_writer),
            ..Self::default()
        }
    }

    pub fn with_billing_reader_for_tests(repository: Arc<dyn BillingReadRepository>) -> Self {
        Self {
            billing_reader: Some(repository),
            ..Self::default()
        }
    }

    pub fn with_auth_and_wallet_for_tests<T>(
        auth_api_key_repository: Arc<dyn AuthApiKeyReadRepository>,
        wallet_repository: Arc<T>,
    ) -> Self
    where
        T: aether_data_contracts::repository::wallet::WalletRepository + 'static,
    {
        let wallet_reader: Arc<dyn WalletReadRepository> = wallet_repository.clone();
        let wallet_writer: Arc<dyn WalletWriteRepository> = wallet_repository;
        Self {
            auth_api_key_reader: Some(auth_api_key_repository),
            wallet_reader: Some(wallet_reader),
            wallet_writer: Some(wallet_writer),
            ..Self::default()
        }
    }

    pub fn with_auth_wallet_and_usage_for_tests<TWallet, TUsage>(
        auth_api_key_repository: Arc<dyn AuthApiKeyReadRepository>,
        wallet_repository: Arc<TWallet>,
        usage_repository: Arc<TUsage>,
    ) -> Self
    where
        TWallet: aether_data_contracts::repository::wallet::WalletRepository + 'static,
        TUsage: UsageRepository + 'static,
    {
        let wallet_reader: Arc<dyn WalletReadRepository> = wallet_repository.clone();
        let wallet_writer: Arc<dyn WalletWriteRepository> = wallet_repository;
        let usage_reader: Arc<dyn UsageReadRepository> = usage_repository.clone();
        let usage_writer: Arc<dyn UsageWriteRepository> = usage_repository;
        Self {
            auth_api_key_reader: Some(auth_api_key_repository),
            usage_reader: Some(usage_reader),
            usage_writer: Some(usage_writer),
            wallet_reader: Some(wallet_reader),
            wallet_writer: Some(wallet_writer),
            ..Self::default()
        }
    }

    pub fn with_usage_billing_and_wallet_for_tests<TUsage, TWallet>(
        usage_repository: Arc<TUsage>,
        billing_repository: Arc<dyn BillingReadRepository>,
        wallet_repository: Arc<TWallet>,
    ) -> Self
    where
        TUsage: UsageRepository + 'static,
        TWallet: aether_data_contracts::repository::wallet::WalletRepository + 'static,
    {
        let usage_reader: Arc<dyn UsageReadRepository> = usage_repository.clone();
        let usage_writer: Arc<dyn UsageWriteRepository> = usage_repository;
        let wallet_reader: Arc<dyn WalletReadRepository> = wallet_repository.clone();
        let wallet_writer: Arc<dyn WalletWriteRepository> = wallet_repository;

        Self {
            billing_reader: Some(billing_repository),
            usage_reader: Some(usage_reader),
            usage_writer: Some(usage_writer),
            wallet_reader: Some(wallet_reader),
            wallet_writer: Some(wallet_writer),
            ..Self::default()
        }
    }

    pub fn with_provider_quota_repository_for_tests<T>(repository: Arc<T>) -> Self
    where
        T: ProviderQuotaRepository + 'static,
    {
        let provider_quota_reader: Arc<dyn ProviderQuotaReadRepository> = repository.clone();
        let provider_quota_writer: Arc<dyn ProviderQuotaWriteRepository> = repository;

        Self {
            provider_quota_reader: Some(provider_quota_reader),
            provider_quota_writer: Some(provider_quota_writer),
            ..Self::default()
        }
    }
}

/// Test-only builder for GatewayDataState fixtures.
///
/// Repository setters install the reader and writer halves from a single
/// concrete Arc<T>; this is exactly what every with_a_b_c_d_for_tests
/// permutation spelled out by hand. Slots that are never set stay None and
/// config defaults to GatewayDataConfig::disabled(), so a fixture reads as the
/// list of repositories it actually needs. New fixtures should compose these
/// setters instead of adding another permutation constructor.
pub struct GatewayDataStateFixture {
    state: GatewayDataState,
}

impl Default for GatewayDataStateFixture {
    fn default() -> Self {
        Self::new()
    }
}

impl GatewayDataStateFixture {
    pub fn new() -> Self {
        Self {
            state: GatewayDataState::default(),
        }
    }

    pub fn with_encryption_key(mut self, encryption_key: impl Into<String>) -> Self {
        self.state.config = GatewayDataConfig::disabled().with_encryption_key(encryption_key);
        self
    }

    pub fn with_auth_api_key_reader(
        mut self,
        repository: Arc<dyn AuthApiKeyReadRepository>,
    ) -> Self {
        self.state.auth_api_key_reader = Some(repository);
        self
    }

    pub fn with_auth_api_key_repository<T>(mut self, repository: Arc<T>) -> Self
    where
        T: AuthApiKeyReadRepository + AuthApiKeyWriteRepository + 'static,
    {
        self.state.auth_api_key_reader = Some(repository.clone());
        self.state.auth_api_key_writer = Some(repository);
        self
    }

    pub fn with_candidate_selection_reader(
        mut self,
        repository: Arc<dyn MinimalCandidateSelectionReadRepository>,
    ) -> Self {
        self.state.minimal_candidate_selection_reader = Some(repository);
        self
    }

    pub fn with_provider_catalog_reader(
        mut self,
        repository: Arc<dyn ProviderCatalogReadRepository>,
    ) -> Self {
        self.state.provider_catalog_reader = Some(repository);
        self
    }

    pub fn with_provider_catalog_repository<T>(mut self, repository: Arc<T>) -> Self
    where
        T: ProviderCatalogReadRepository + ProviderCatalogWriteRepository + 'static,
    {
        self.state.provider_catalog_reader = Some(repository.clone());
        self.state.provider_catalog_writer = Some(repository);
        self
    }

    pub fn with_request_candidate_repository<T>(mut self, repository: Arc<T>) -> Self
    where
        T: RequestCandidateRepository + 'static,
    {
        self.state.request_candidate_reader = Some(repository.clone());
        self.state.request_candidate_writer = Some(repository);
        self
    }

    pub fn with_usage_repository<T>(mut self, repository: Arc<T>) -> Self
    where
        T: UsageRepository + 'static,
    {
        self.state.usage_reader = Some(repository.clone());
        self.state.usage_writer = Some(repository);
        self
    }

    pub fn with_billing_reader(mut self, repository: Arc<dyn BillingReadRepository>) -> Self {
        self.state.billing_reader = Some(repository);
        self
    }

    pub fn with_wallet_repository<T>(mut self, repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::wallet::WalletRepository + 'static,
    {
        self.state.wallet_reader = Some(repository.clone());
        self.state.wallet_writer = Some(repository);
        self
    }

    pub fn with_gemini_file_mapping_repository<T>(mut self, repository: Arc<T>) -> Self
    where
        T: aether_data_contracts::repository::gemini_file_mappings::GeminiFileMappingRepository
            + 'static,
    {
        self.state.gemini_file_mapping_reader = Some(repository.clone());
        self.state.gemini_file_mapping_writer = Some(repository);
        self
    }

    pub fn build(self) -> GatewayDataState {
        self.state
    }
}
