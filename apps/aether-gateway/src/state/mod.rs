use super::error::GatewayError;

mod admin_types;
mod app;
mod bootstrap_admin;
mod cache;
mod catalog;
mod catalog_credentials;
mod catalog_proxy;
mod core;
mod cors;
mod instance;
mod integrations;
mod oauth;
mod proxy;
mod response_header_rules_port;
mod routing_profiles;
mod runtime;
mod scheduler_affinity_writer;
mod secrets_rotation;
#[cfg(test)]
mod testing;
mod types;

pub(crate) use self::admin_types::{
    AdminBillingCollectorRecord, AdminBillingCollectorWriteInput, AdminBillingMutationOutcome,
    AdminBillingPresetApplyResult, AdminBillingRuleRecord, AdminBillingRuleWriteInput,
    AdminSecurityBlacklistEntry, AdminWalletPaymentOrderRecord, AdminWalletRefundRecord,
    AdminWalletTransactionRecord, BillingPlanRecord, BillingPlanWriteInput,
    PaymentGatewayConfigRecord, PaymentGatewaySecretCasUpdate, UserDailyQuotaAvailabilityRecord,
    UserPlanEntitlementRecord,
};

#[cfg(test)]
pub(crate) use aether_data_contracts::repository::wallet::AdminPaymentCallbackRecord;

pub use self::app::AppState;
pub(crate) use self::app::{
    upstream_target_gate_auto_limit, upstream_target_gate_limit_from_env,
    FrontdoorRuntimeGuardConfig, REQUEST_BODY_BUFFER_PERMIT_BYTES,
};
#[cfg(test)]
pub(crate) use self::cache::PROVIDER_TRANSPORT_SNAPSHOT_CACHE_TTL;
pub(crate) use self::cache::{ProviderTransportSnapshotCache, AUTH_API_KEY_LAST_USED_TTL};
#[cfg(test)]
pub(crate) use self::catalog_proxy::seal_endpoint_proxy_password_for_tests;
pub use self::cors::FrontdoorCorsConfig;
pub(crate) use self::instance::resolve_gateway_instance_id;
pub(crate) use self::oauth::{
    provider_transport_context_allows_credential_rotation, AgentIdentityAuthConfigFence,
    CodexRuntimeOAuthObservation, ProviderTransportCredentialFence,
};
#[cfg(test)]
pub(crate) use self::proxy::seal_proxy_node_password_for_tests;
pub(crate) use self::proxy::unavailable_proxy_snapshot;
pub(crate) use self::types::{
    AdminWalletMutationOutcome, GatewayAdminPaymentCallbackView, GatewayUserPreferenceView,
    GatewayUserSessionView, LocalExecutionRuntimeMissDiagnostic, LocalMutationOutcome,
    LocalProviderDeleteTaskState,
};
#[cfg(test)]
pub(crate) use super::data::GatewayDataState;
use super::provider_transport::provider_transport_snapshot_looks_refreshed;

pub use secrets_rotation::SecretRotationSummary;
