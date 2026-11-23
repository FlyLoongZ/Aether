//! The endpoint request bodies, and nothing else.
//!
//! The four pure projections this module used to wrap (`normalize_endpoint_api_format`,
//! `key_api_formats_without_entry`, `endpoint_key_counts_by_format`,
//! `build_admin_provider_endpoint_response`) are
//! [`aether_domain_values::provider::endpoints`] itself — the app's wrappers were
//! one-line forwards, so the call sites here name the leaf crate directly. What is
//! left is the two request shapes and the typed patch, all of which the app's
//! `handlers/admin/request/**` also spells, which is why they are `pub`.

use crate::shared::AdminTypedObjectPatch;
use serde::Deserialize;

fn default_admin_endpoint_max_retries() -> i32 {
    2
}

#[derive(Debug, Deserialize)]
pub struct AdminProviderEndpointCreateRequest {
    pub provider_id: String,
    pub api_format: String,
    pub base_url: String,
    #[serde(default)]
    pub custom_path: Option<String>,
    #[serde(default)]
    pub header_rules: Option<serde_json::Value>,
    #[serde(default)]
    pub body_rules: Option<serde_json::Value>,
    #[serde(default = "default_admin_endpoint_max_retries")]
    pub max_retries: i32,
    #[serde(default)]
    pub config: Option<serde_json::Value>,
    #[serde(default)]
    pub proxy: Option<serde_json::Value>,
    #[serde(default)]
    pub format_acceptance_config: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct AdminProviderEndpointUpdateRequest {
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub custom_path: Option<String>,
    #[serde(default)]
    pub header_rules: Option<serde_json::Value>,
    #[serde(default)]
    pub body_rules: Option<serde_json::Value>,
    #[serde(default)]
    pub max_retries: Option<i32>,
    #[serde(default)]
    pub is_active: Option<bool>,
    #[serde(default)]
    pub config: Option<serde_json::Value>,
    #[serde(default)]
    pub proxy: Option<serde_json::Value>,
    #[serde(default)]
    pub format_acceptance_config: Option<serde_json::Value>,
}

pub type AdminProviderEndpointUpdatePatch =
    AdminTypedObjectPatch<AdminProviderEndpointUpdateRequest>;
