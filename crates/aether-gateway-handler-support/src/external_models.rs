//! The provider ids the admin UI is allowed to label "official".
//!
//! The list is a product decision, not a protocol one: it is what the external
//! models page queries to decide whether a provider row is first-party. It lives
//! here because both the external-models response and the response marker
//! ([`crate::request_utils::mark_external_models_official_providers`]) read it.

pub const OFFICIAL_EXTERNAL_MODEL_PROVIDERS: &[&str] = &[
    "anthropic",
    "openai",
    "google",
    "google-vertex",
    "azure",
    "amazon-bedrock",
    "xai",
    "meta",
    "deepseek",
    "mistral",
    "cohere",
    "zhipuai",
    "alibaba",
    "minimax",
    "moonshot",
    "baichuan",
    "ai21",
];
