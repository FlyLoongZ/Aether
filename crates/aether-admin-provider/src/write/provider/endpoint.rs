//! The generated-endpoint record for a fixed-type provider.
//!
//! Two pure builders over the templates that ship in `aether-provider-transport`:
//! `build_admin_fixed_provider_endpoint_defaults` (what the template says the
//! endpoint should look like) and `build_admin_fixed_provider_endpoint_record`
//! (that, as a row).
//!
//! Both are read by `super::template`, which diffs the template against what is
//! stored and only writes the endpoints that actually changed. Keeping
//! "defaults" separate from "record" is what lets the reconciler compare an
//! existing row field by field without building a whole new one first.

/// The instant form of the caller's injected `now`.
fn now_instant(now_unix_secs: u64) -> chrono::DateTime<chrono::Utc> {
    i64::try_from(now_unix_secs)
        .ok()
        .and_then(|secs| chrono::DateTime::<chrono::Utc>::from_timestamp(secs, 0))
        .unwrap_or_else(chrono::Utc::now)
}

use crate::pure::normalize_admin_base_url;
use aether_ai_formats::admin_endpoint::admin_endpoint_signature_parts;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogProvider,
};
use aether_provider_transport::provider_types::{
    FixedProviderEndpointTemplate, FixedProviderTemplate,
};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AdminFixedProviderEndpointDefaults {
    pub(crate) api_format: String,
    pub(crate) api_family: String,
    pub(crate) endpoint_kind: String,
    pub(crate) is_active: bool,
    pub(crate) base_url: String,
    pub(crate) header_rules: Option<serde_json::Value>,
    pub(crate) body_rules: Option<serde_json::Value>,
    pub(crate) max_retries: Option<i32>,
    pub(crate) custom_path: Option<String>,
    pub(crate) config: Option<serde_json::Value>,
    pub(crate) format_acceptance_config: Option<serde_json::Value>,
    pub(crate) proxy: Option<serde_json::Value>,
}

pub(crate) fn build_admin_fixed_provider_endpoint_defaults(
    provider: &StoredProviderCatalogProvider,
    template: &FixedProviderTemplate,
    endpoint_template: &FixedProviderEndpointTemplate,
) -> Result<AdminFixedProviderEndpointDefaults, String> {
    let (normalized_api_format, api_family, endpoint_kind) =
        admin_endpoint_signature_parts(endpoint_template.api_format)
            .ok_or_else(|| format!("无效的 api_format: {}", endpoint_template.api_format))?;
    let body_rules = admin_default_body_rules_for_signature(
        normalized_api_format,
        Some(provider.provider_type.as_str()),
    )
    .and_then(|(_, rules)| (!rules.is_empty()).then_some(serde_json::Value::Array(rules)));

    Ok(AdminFixedProviderEndpointDefaults {
        api_format: normalized_api_format.to_string(),
        api_family: api_family.to_string(),
        endpoint_kind: endpoint_kind.to_string(),
        is_active: true,
        base_url: normalize_admin_base_url(template.base_url)?,
        header_rules: None,
        body_rules,
        max_retries: Some(provider.max_retries.unwrap_or(2)),
        custom_path: endpoint_template.custom_path.map(ToOwned::to_owned),
        config: fixed_provider_endpoint_default_config(endpoint_template),
        format_acceptance_config: None,
        proxy: None,
    })
}

/// The default body rules a generated endpoint starts with.
///
/// Copied verbatim from `apps/aether-gateway/src/api/ai/registry.rs`, which keeps
/// its own copy for the endpoint-CRUD path. It normalizes the signature (so an
/// unknown `api_format` yields no rules) and then ignores `provider_type`:
/// today there are no per-provider default body rules, so the caller's
/// `(!rules.is_empty()).then_some(..)` collapses to `None` for every template.
/// The helper is kept rather than deleted so that when the app grows real
/// defaults the two copies stay visibly the same shape and the admin write path
/// picks them up with no further plumbing.
fn admin_default_body_rules_for_signature(
    api_format: &str,
    provider_type: Option<&str>,
) -> Option<(String, Vec<serde_json::Value>)> {
    let normalized_api_format =
        aether_ai_formats::admin_endpoint::normalize_admin_endpoint_signature(api_format)?
            .to_string();
    let _ = provider_type;
    Some((normalized_api_format, Vec::new()))
}

pub(crate) fn build_admin_fixed_provider_endpoint_record(
    provider: &StoredProviderCatalogProvider,
    template: &FixedProviderTemplate,
    endpoint_template: &FixedProviderEndpointTemplate,
) -> Result<StoredProviderCatalogEndpoint, String> {
    let defaults =
        build_admin_fixed_provider_endpoint_defaults(provider, template, endpoint_template)?;
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);

    StoredProviderCatalogEndpoint::new(
        Uuid::new_v4().to_string(),
        provider.id.clone(),
        defaults.api_format,
        Some(defaults.api_family),
        Some(defaults.endpoint_kind),
        defaults.is_active,
    )
    .map_err(|err| err.to_string())?
    .with_timestamps(
        Some(now_instant(now_unix_secs)),
        Some(now_instant(now_unix_secs)),
    )
    .with_transport_fields(
        defaults.base_url,
        defaults.header_rules,
        defaults.body_rules,
        defaults.max_retries,
        defaults.custom_path,
        defaults.config,
        defaults.format_acceptance_config,
        defaults.proxy,
    )
    .map_err(|err| err.to_string())
}

fn fixed_provider_endpoint_default_config(
    endpoint_template: &FixedProviderEndpointTemplate,
) -> Option<serde_json::Value> {
    let mut config = serde_json::Map::new();
    for default in endpoint_template.config_defaults {
        config.insert(default.key.to_string(), default.value.to_json_value());
    }
    (!config.is_empty()).then_some(serde_json::Value::Object(config))
}
