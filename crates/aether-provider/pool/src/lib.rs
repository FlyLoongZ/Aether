//! Provider pool policy and quota adapters.
//!
//! The pure rules — quota window math, account-exhaustion decisions, the
//! scheduling-preset payload and the admin `pool` / `redaction` / `status`
//! projections — live in `aether-provider-pool-policy`. This request-path crate
//! consumes them and supplies the adapter facts, so neither crate keeps a
//! second copy of a rule and the policy crate never depends back on this one.
//!
//! `demand` and `execution_activity` are the provider in-flight guards and the node-local
//! provider and model activity they feed. They only need a `RuntimeState` handle, so they
//! live here too; the gateway keeps thin wrappers for the parts that resolve gateway
//! data-layer state (the per-key concurrency limit) before calling in.

pub mod config;
pub mod demand;
pub mod execution_activity;

mod capability;
mod plan;
mod presets;
mod provider;
mod quota;
mod quota_refresh;
mod service;

pub mod providers;

pub use capability::{ProviderPoolCapabilities, ProviderPoolCapability};
pub use demand::{
    acquire_provider_pool_execution_guard, acquire_provider_pool_execution_guard_unobserved,
    provider_pool_burst_pending, provider_pool_burst_pending_key, provider_pool_desired_hot,
    provider_pool_live_in_flight_count, read_provider_pool_demand_snapshot,
    sample_provider_pool_demand, ProviderPoolDemandSnapshot, ProviderPoolInFlightAdmission,
    ProviderPoolInFlightGuard,
};
pub use execution_activity::{ExecutionActivity, ExecutionActivityGuard};
pub use plan::{derive_oauth_plan_type, derive_plan_tier, normalize_provider_plan_tier};
pub use presets::{
    build_admin_pool_scheduling_presets_payload, normalize_provider_scheduling_presets,
    provider_pool_scheduling_preset_providers,
};
pub use provider::{ProviderPoolAdapter, ProviderPoolMemberInput};
pub use providers::{
    build_antigravity_pool_quota_request, build_antigravity_pool_quota_summary_request,
    build_claude_code_pool_quota_request, build_codex_pool_quota_request,
    build_codex_pool_reset_credit_consume_request, build_codex_pool_reset_credits_request,
    build_kiro_pool_quota_request, build_xai_pool_billing_request, build_xai_pool_user_request,
    AntigravityProviderPoolAdapter, ClaudeCodeProviderPoolAdapter, CodexProviderPoolAdapter,
    DefaultProviderPoolAdapter, KiroPoolQuotaAuthInput, KiroProviderPoolAdapter,
    UnsupportedQuotaProviderPoolAdapter, XaiProviderPoolAdapter,
    ANTIGRAVITY_FETCH_AVAILABLE_MODELS_PATH, ANTIGRAVITY_RETRIEVE_USER_QUOTA_SUMMARY_PATH,
    CODEX_WHAM_RESET_CREDITS_CONSUME_URL, CODEX_WHAM_RESET_CREDITS_URL, CODEX_WHAM_USAGE_URL,
    KIRO_USAGE_LIMITS_PATH, KIRO_USAGE_SDK_VERSION, XAI_BILLING_PATH, XAI_USER_PATH,
};
pub use quota::{
    provider_pool_codex_metadata_has_account_quota, provider_pool_key_account_quota_exhausted,
    provider_pool_key_minimum_quota_reached, provider_pool_key_model_quota_exhausted,
    provider_pool_key_model_quota_hard_blocked, provider_pool_key_quota_hard_blocked,
    provider_pool_key_scheduling_label, provider_pool_member_quota_snapshot,
    provider_pool_quota_metadata_provider_type, provider_pool_quota_metadata_updated_at,
    provider_pool_quota_snapshot_updated_at, provider_pool_reset_deadline_elapsed,
};
pub use quota_refresh::ProviderPoolQuotaRequestSpec;
pub use service::ProviderPoolService;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
