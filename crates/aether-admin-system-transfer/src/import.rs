//! The import half of the system transfer document.
//!
//! Prevalidate, then write, journalling as it goes. The prevalidation pass touches no row: it
//! resolves what already exists, simulates the identity collisions an overwrite would create,
//! rejects a checkpoint whose stable ids have disappeared, and refuses to seal a credential
//! whose destination fields changed in the same document.
//!
//! The write pass records every row it created or changed, with its post-state, into an
//! `AggregateMutationJournal`. The config and user repositories cannot share a transaction, so
//! the journal is the compensation: `rollback_created_*` deletes what this invocation created,
//! `rollback_existing_*` restores what it changed through owner-checked compare-and-swap, and a
//! row another writer moved reports "skipped".

use aether_admin_api::AdminAppState;
use aether_admin_model::external_cache::ADMIN_EXTERNAL_MODELS_PROXY_NODE_CONFIG_KEY;
use aether_domain_provider::endpoints_admin::payloads::AdminProviderEndpointUpdatePatch;
use aether_domain_provider::oauth_quota::provisioning::ensure_codex_credential_generation_rotated;
use aether_domain_provider::pool::config::admin_provider_pool_config;
use aether_domain_provider::shared::key_write::build_provider_catalog_key_admin_cas_update;
use aether_domain_provider::shared::payloads::{
    AdminProviderCreateRequest, AdminProviderKeyCreateRequest, AdminProviderKeyUpdatePatch,
    AdminProviderUpdatePatch,
};
use aether_domain_provider::write::keys::build_admin_update_provider_key_record_with_existing_keys;
use aether_domain_provider::ProviderHost;
use aether_domain_system::configs::{
    apply_admin_system_config_update, is_sensitive_admin_system_config_key,
};
use aether_domain_users::{
    hash_admin_user_api_key, normalize_admin_feature_settings, normalize_admin_list_policy_mode,
    normalize_admin_rate_limit_policy_mode, normalize_admin_user_api_formats,
    normalize_admin_user_ip_rules, normalize_admin_user_string_list, UsersHost,
};
use aether_domain_values::provider::endpoints as admin_provider_endpoints_pure;
use aether_domain_values::provider::models_write as admin_provider_models_write_pure;
use aether_domain_values::provider::redaction::{
    admin_restore_secret_safe_body_rules, admin_restore_secret_safe_header_rules,
    admin_restore_secret_safe_json, admin_restore_secret_safe_proxy,
};
use aether_domain_values::system::{
    normalize_admin_system_config_key, parse_admin_system_config_array,
    parse_admin_system_config_import_request, parse_admin_system_config_nested_array,
    parse_admin_system_config_optional_object, parse_admin_system_config_update,
    AdminImportMergeMode, AdminSystemConfigEndpoint as ImportedEndpoint,
    AdminSystemConfigEntry as ImportedSystemConfig,
    AdminSystemConfigGlobalModel as ImportedGlobalModel, AdminSystemConfigImportCounter,
    AdminSystemConfigImportStats, AdminSystemConfigLdap as ImportedLdapConfig,
    AdminSystemConfigOAuthProvider as ImportedOAuthProvider,
    AdminSystemConfigProvider as ImportedProvider,
    AdminSystemConfigProviderKey as ImportedProviderKey,
    AdminSystemConfigProviderModel as ImportedProviderModel,
    AdminSystemConfigProxyNode as ImportedProxyNode, ADMIN_SYSTEM_USERS_SUPPORTED_VERSIONS,
};
use aether_ai_formats::admin_endpoint::admin_endpoint_signature_parts;
use aether_ai_planner::pool_scores::build_provider_key_pool_score_upsert;
use aether_contracts::handler_values::normalize_admin_base_url;
use aether_contracts::ContractError;
use aether_data_contracts::repository::auth_modules::{
    CompareAndSwapLdapConfigResult, LdapBindPasswordUpdate, StoredLdapModuleConfig,
};
use aether_data_contracts::repository::global_models::{
    CreateAdminGlobalModelRecord, UpdateAdminGlobalModelRecord, UpsertAdminProviderModelRecord,
};
use aether_data_contracts::repository::oauth_providers::{
    EncryptedSecretUpdate, UpsertOAuthProviderConfigRecord,
};
use aether_data_contracts::repository::pool_scores::PoolMemberScoreUpsertMode;
use aether_data_contracts::repository::provider_catalog::StoredProviderCatalogKey;
use aether_data_contracts::repository::system::{
    AdminSystemStatsUserDailyAggregate, AdminSystemUsageAggregateImportMode,
    AdminSystemUsageAggregateImportSummary, AdminSystemUsageAggregateSnapshot,
};
use aether_data_contracts::repository::wallet::{StoredWalletSnapshot, WalletLookupKey};
use aether_gateway_handler_support::normalize::{
    normalize_json_array, normalize_json_object, normalize_string_list,
};
use aether_system_config::{
    canonicalize_provider_ops_base_url, ldap_attribute_description_is_valid,
    ldap_distinguished_name_is_valid, ldap_search_filter_is_valid,
    normalize_ldap_transport_server_url, provider_ops_credential_binding_from_config,
    seal_auth_api_key_secret, seal_provider_ops_credential, ProviderCatalogCredentialField,
    PROVIDER_OPS_PERSISTENT_SECRET_FIELDS, PROVIDER_OPS_TRANSIENT_METADATA_FIELDS,
    PROVIDER_OPS_TRANSIENT_SECRET_FIELDS,
};
use axum::{body::Bytes, http};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use crate::export::{
    is_interactive_export_private_system_config_key, SystemExportMode,
    ADMIN_SYSTEM_DATA_EXPORT_VERSION, ADMIN_SYSTEM_EXPORT_CREDENTIALS_NOT_EXPORTED,
};
use crate::host::SystemTransferHost;
mod prevalidate;
mod wallet;
pub use wallet::ImportOutcome;
pub(crate) use wallet::*;
mod rollback;
pub(crate) use rollback::*;
mod users;
pub use users::{import_admin_system_users, import_admin_system_users_in_mode};
use users::*;
mod config;
pub use config::{import_admin_system_config, import_admin_system_config_in_mode};
use config::*;
pub(crate) use prevalidate::*;
mod helpers;
mod seed;
mod aggregate;
pub use aggregate::{import_admin_system_data, import_admin_system_data_in_mode};
pub use seed::seed_imported_oauth_pool_score;
use seed::*;
pub(crate) use helpers::*;


/// Which import this is.
///
/// Three independent decisions: whether credentials are restored, whether operational active flags are
/// restored, and whether the document is a rollback checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemImportMode {
    InteractiveUpload,
    RecoveryBackup,
    /// Internal aggregate rollback. Credentials remain redacted, but operational active flags
    /// from the checkpoint are restored exactly like a recovery backup.
    RollbackCheckpoint,
    /// Internal aggregate rollback for a recovery backup. Unlike the interactive checkpoint,
    /// this mode carries the encrypted/decrypted credential fields needed to restore values that
    /// the failed recovery import may already have overwritten.
    RecoveryRollbackCheckpoint,
}

impl SystemImportMode {
    fn restores_credentials(self) -> bool {
        matches!(
            self,
            Self::RecoveryBackup | Self::RecoveryRollbackCheckpoint
        )
    }

    fn preserves_active_state(self) -> bool {
        matches!(
            self,
            Self::RecoveryBackup | Self::RollbackCheckpoint | Self::RecoveryRollbackCheckpoint
        )
    }

    fn is_rollback_checkpoint(self) -> bool {
        matches!(
            self,
            Self::RollbackCheckpoint | Self::RecoveryRollbackCheckpoint
        )
    }

    fn allows_audit_admin_restore(self) -> bool {
        matches!(
            self,
            Self::RecoveryBackup | Self::RecoveryRollbackCheckpoint
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImportedApiKeyMaterial {
    key_hash: String,
    key_plaintext: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ExistingWalletMutation {
    before: StoredWalletSnapshot,
    // `None` means the import observed an existing wallet but did not receive a
    // verifiable post-write snapshot. Rollback must report that as a failure
    // rather than guessing or applying an owner-blind overwrite.
    after: Option<StoredWalletSnapshot>,
}

#[derive(Debug, Clone)]
pub(crate) struct ExistingUserMutation {
    before_auth: aether_data_contracts::repository::users::StoredUserAuthRecord,
    after_auth: aether_data_contracts::repository::users::StoredUserAuthRecord,
    before_export: Option<aether_data_contracts::repository::users::StoredUserExportRow>,
    after_export: Option<aether_data_contracts::repository::users::StoredUserExportRow>,
    before_model_capability_settings: Option<Value>,
    after_model_capability_settings: Option<Value>,
    before_feature_settings: Option<Value>,
    after_feature_settings: Option<Value>,
    before_group_ids: Vec<String>,
    after_group_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ExistingUserGroupMutation {
    before: aether_data_contracts::repository::users::StoredUserGroup,
    after: aether_data_contracts::repository::users::StoredUserGroup,
}

#[derive(Debug, Clone)]
pub(crate) struct ExistingApiKeyMutation {
    before: aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
    after: aether_data_contracts::repository::auth::StoredAuthApiKeyExportRecord,
}

/// Builds the export row a rollback would have captured, from the auth row.
///
/// Only reached when the host answers `Some` for `host_local_auth_users`, a test build's
/// overlay, and the data layer has no export row for the user; in production the branch is dead.
/// Import an aggregate config+users document.
#[cfg(test)]
#[path = "import/tests.rs"]
mod tests;
