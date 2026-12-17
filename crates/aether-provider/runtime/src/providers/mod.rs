pub mod antigravity;
pub mod codex;
pub mod default;
pub mod kiro;
pub mod unsupported;
pub mod xai;

pub use antigravity::AntigravityProviderQuotaAdapter;
pub use antigravity::{
    build_antigravity_quota_request, build_antigravity_quota_summary_request,
    ANTIGRAVITY_FETCH_AVAILABLE_MODELS_PATH, ANTIGRAVITY_RETRIEVE_USER_QUOTA_SUMMARY_PATH,
};
pub use codex::CodexProviderQuotaAdapter;
pub use codex::{
    build_codex_quota_request, build_codex_reset_credit_consume_request,
    build_codex_reset_credits_request, CODEX_WHAM_RESET_CREDITS_CONSUME_URL,
    CODEX_WHAM_RESET_CREDITS_URL, CODEX_WHAM_USAGE_URL,
};
pub use default::DefaultProviderQuotaAdapter;
pub use kiro::KiroProviderQuotaAdapter;
pub use kiro::{
    build_kiro_quota_request, KiroQuotaAuthInput, KIRO_USAGE_LIMITS_PATH, KIRO_USAGE_SDK_VERSION,
};
pub use unsupported::{UnsupportedQuotaProviderQuotaAdapter, VERTEX_AI_PROVIDER_ADAPTER};
pub use xai::{
    build_xai_billing_request, build_xai_user_request, XaiProviderQuotaAdapter, XAI_BILLING_PATH,
    XAI_USER_PATH,
};
