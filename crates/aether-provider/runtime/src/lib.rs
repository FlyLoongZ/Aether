//! Provider quota and request-admission adapters.
//!
//! The pure rules — quota window math, account-exhaustion decisions, the
//! admin `redaction` / `status` projections — live in
//! `aether-provider-policy`. This request-path crate consumes them and
//! supplies the adapter facts, so neither crate keeps a second copy of a rule
//! and the policy crate never depends back on this one.
//!
//! `demand` and `execution_activity` are the provider in-flight guards and the node-local
//! provider and model activity they feed. They only need a `RuntimeState` handle, so they
//! live here too; the gateway keeps thin wrappers for the parts that resolve gateway
//! data-layer state (the per-key concurrency limit) before calling in.

pub mod demand;
pub mod execution_activity;

mod capability;
mod plan;
mod provider;
mod quota;
mod quota_refresh;
mod service;

pub mod providers;

pub use capability::{ProviderQuotaCapabilities, ProviderQuotaCapability};
pub use demand::{
    acquire_provider_execution_guard, acquire_provider_execution_guard_unobserved,
    provider_burst_pending, provider_burst_pending_key, provider_desired_hot,
    provider_live_in_flight_count, read_provider_admission_snapshot, sample_provider_admission,
    ProviderDemandSnapshot, ProviderInFlightAdmission, ProviderInFlightGuard,
};
pub use execution_activity::{ExecutionActivity, ExecutionActivityGuard};
pub use plan::{derive_oauth_plan_type, derive_plan_tier, normalize_provider_plan_tier};
pub use provider::{ProviderQuotaAdapter, ProviderQuotaMemberInput};
pub use providers::{
    build_antigravity_quota_request, build_antigravity_quota_summary_request,
    build_codex_quota_request, build_codex_reset_credit_consume_request,
    build_codex_reset_credits_request, build_kiro_quota_request, build_xai_billing_request,
    build_xai_user_request, AntigravityProviderQuotaAdapter, CodexProviderQuotaAdapter,
    DefaultProviderQuotaAdapter, KiroProviderQuotaAdapter, KiroQuotaAuthInput,
    UnsupportedQuotaProviderQuotaAdapter, XaiProviderQuotaAdapter,
    ANTIGRAVITY_FETCH_AVAILABLE_MODELS_PATH, ANTIGRAVITY_RETRIEVE_USER_QUOTA_SUMMARY_PATH,
    CODEX_WHAM_RESET_CREDITS_CONSUME_URL, CODEX_WHAM_RESET_CREDITS_URL, CODEX_WHAM_USAGE_URL,
    KIRO_USAGE_LIMITS_PATH, KIRO_USAGE_SDK_VERSION, XAI_BILLING_PATH, XAI_USER_PATH,
};
pub use quota::{
    provider_codex_metadata_has_account_quota, provider_key_account_quota_exhausted,
    provider_key_minimum_quota_reached, provider_key_model_quota_exhausted,
    provider_key_model_quota_hard_blocked, provider_key_quota_hard_blocked,
    provider_key_scheduling_label, provider_member_quota_snapshot,
    provider_quota_metadata_provider_type, provider_quota_metadata_updated_at,
    provider_quota_snapshot_updated_at, provider_reset_deadline_elapsed,
};
pub use quota_refresh::ProviderQuotaRequestSpec;
pub use service::ProviderQuotaService;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
