//! The two endpoint record builders the endpoint routes call.
//!
//! `POST` or `PATCH` on one endpoint is a validation funnel, not a write: this decides whether the
//! request may become a row, and the host stores it. Every failure is a `400` detail, unchanged.
//!
//! Four rules live here. `api_format` must parse into the `(signature, family, kind)` triple the
//! scheduler routes on. A create whose normalized format the provider already has is refused,
//! since two endpoints for one format would make "which one does this request use" a resolver
//! question. A template-driven provider's endpoints are reconciled, so a hand-written create is
//! refused and a patch keeps the template's overrides in step. The upstream stream policy is
//! enforced on the effective config: OpenAI Search is non-streaming upstream, a Codex Responses
//! endpoint is pinned to forced streaming. `admin_requested_force_stream` recognizes the same
//! spellings as `aether_ai_formats`'s upstream stream policy, but asks a narrower question and
//! answers `bool`: a numeric policy is not `auto` here — the integer `1` asks for streaming and is
//! refused on Search, every other number does not ask.

use crate::endpoints_admin::payloads::{
    AdminProviderEndpointCreateRequest, AdminProviderEndpointUpdatePatch,
};
use crate::host::ProviderHost;
use aether_admin_api::AdminAppState;
use aether_domain_values::provider::endpoints as admin_provider_endpoints_pure;
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogProvider,
};
use std::time::{SystemTime, UNIX_EPOCH};

/// A create body, validated into the row it would store.
///
/// The host's `build_admin_create_provider_endpoint_record` forwards here, and
/// `endpoints_admin::create` still spells it as a host method.
pub async fn build_admin_create_provider_endpoint_record<H: ProviderHost + ?Sized>(
    state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    payload: AdminProviderEndpointCreateRequest,
) -> Result<StoredProviderCatalogEndpoint, String> {
    if payload.provider_id.trim() != provider.id {
        return Err("provider_id 不匹配".to_string());
    }
    if aether_provider_transport::provider_types::provider_type_is_fixed(&provider.provider_type) {
        return Err("固定类型 Provider 不允许手动新增 Endpoint".to_string());
    }
    if !(0..=999).contains(&payload.max_retries) {
        return Err("max_retries 必须在 0 到 999 之间".to_string());
    }

    let (normalized_api_format, api_family, endpoint_kind) =
        aether_ai_formats::admin_endpoint::admin_endpoint_signature_parts(&payload.api_format)
            .ok_or_else(|| format!("无效的 api_format: {}", payload.api_format))?;
    validate_admin_endpoint_stream_policy(normalized_api_format, payload.config.as_ref())?;
    aether_provider_transport::validate_anthropic_compatibility_profile_config(
        payload.config.as_ref(),
    )
    .map_err(|_| "无效的 Anthropic compatibility profile".to_string())?;
    let base_url = aether_contracts::handler_values::normalize_admin_base_url(&payload.base_url)?;

    // `ContractError`'s `Debug` is what the app's `GatewayError` `Debug` was here:
    // a data-layer failure while checking for an existing format is rendered as the
    // `400` detail, because the only caller of this builder answers `400` for
    // everything it cannot turn into a row.
    let existing_endpoints = state
        .list_provider_catalog_endpoints_by_provider_ids(std::slice::from_ref(&provider.id))
        .await
        .map_err(|err| format!("{err:?}"))?;
    if existing_endpoints
        .iter()
        .any(|endpoint| endpoint.api_format == normalized_api_format)
    {
        return Err(format!(
            "Provider {} 已存在 {} 格式的 Endpoint",
            provider.name, normalized_api_format
        ));
    }

    // No default body rules: see the module docs — the app's "rules for this
    // format" table is empty for every format, so a create with no `body_rules`
    // stores none.
    let body_rules = payload.body_rules;

    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
        .unwrap_or(0);

    admin_provider_endpoints_pure::build_admin_provider_endpoint_record(
        uuid::Uuid::new_v4().to_string(),
        provider.id.clone(),
        normalized_api_format.to_string(),
        api_family.to_string(),
        endpoint_kind.to_string(),
        base_url,
        payload.custom_path,
        payload.header_rules,
        body_rules,
        payload.max_retries,
        payload.config,
        payload.proxy,
        payload.format_acceptance_config,
        now_unix_secs,
    )
}

/// An update patch, merged onto the stored row and re-validated.
///
/// The host's `build_admin_update_provider_endpoint_record` forwards here, and
/// `endpoints_admin::update` still spells it as a host method.
pub async fn build_admin_update_provider_endpoint_record<H: ProviderHost + ?Sized>(
    _state: &AdminAppState<'_, H>,
    provider: &StoredProviderCatalogProvider,
    existing_endpoint: &StoredProviderCatalogEndpoint,
    patch: AdminProviderEndpointUpdatePatch,
) -> Result<StoredProviderCatalogEndpoint, String> {
    let (fields, payload) = patch.into_parts();
    let provider_type = provider.provider_type.trim().to_ascii_lowercase();

    let mut update_fields = admin_provider_endpoints_pure::AdminProviderEndpointUpdateFields {
        base_url: payload.base_url,
        custom_path: payload.custom_path,
        header_rules: payload.header_rules,
        body_rules: payload.body_rules,
        max_retries: payload.max_retries,
        is_active: payload.is_active,
        config: payload.config,
        proxy: payload.proxy,
        format_acceptance_config: payload.format_acceptance_config,
    };
    if let Some(base_url) = update_fields.base_url.as_deref() {
        update_fields.base_url = Some(aether_contracts::handler_values::normalize_admin_base_url(
            base_url,
        )?);
    }
    let mut updated = admin_provider_endpoints_pure::apply_admin_provider_endpoint_update_fields(
        existing_endpoint,
        |field| fields.contains(field),
        |field| fields.is_null(field),
        &update_fields,
    )?;

    if fields.contains("config") {
        validate_admin_endpoint_stream_policy(
            existing_endpoint.api_format.as_str(),
            updated.config.as_ref(),
        )?;
        aether_provider_transport::validate_anthropic_compatibility_profile_config(
            updated.config.as_ref(),
        )
        .map_err(|_| "无效的 Anthropic compatibility profile".to_string())?;
    }

    if provider_type == "codex"
        && aether_ai_formats::is_openai_responses_format(&existing_endpoint.api_format)
    {
        let has_config_in_payload = fields.contains("config");
        let config_payload = if has_config_in_payload {
            updated
                .config
                .clone()
                .unwrap_or_else(|| serde_json::json!({}))
        } else {
            existing_endpoint
                .config
                .clone()
                .unwrap_or_else(|| serde_json::json!({}))
        };
        let mut config = config_payload.as_object().cloned().unwrap_or_default();
        let requested = config
            .get("upstream_stream_policy")
            .or_else(|| config.get("upstreamStreamPolicy"))
            .or_else(|| config.get("upstream_stream"));
        if has_config_in_payload
            && requested.is_some()
            && !admin_requested_force_stream(requested.expect("checked above"))
        {
            return Err("Codex OpenAI Responses 端点固定为强制流式，不允许修改".to_string());
        }
        config.remove("upstreamStreamPolicy");
        config.remove("upstream_stream");
        config.insert(
            "upstream_stream_policy".to_string(),
            serde_json::json!("force_stream"),
        );
        updated.config = Some(serde_json::Value::Object(config));
    }

    let (_, api_family, endpoint_kind) =
        aether_ai_formats::admin_endpoint::admin_endpoint_signature_parts(&updated.api_format)
            .ok_or_else(|| format!("无效的 api_format: {}", updated.api_format))?;
    updated.api_family = Some(api_family.to_string());
    updated.endpoint_kind = Some(endpoint_kind.to_string());
    crate::write::provider::apply_admin_fixed_provider_endpoint_template_overrides(
        provider,
        existing_endpoint,
        &mut updated,
    )?;
    updated.updated_at = Some(chrono::Utc::now());

    Ok(updated)
}

/// Refuse a stream policy OpenAI Search cannot serve.
///
/// Search runs as a non-streaming upstream call; an endpoint configured to force
/// streaming would be accepted here and then fail on every request.
fn validate_admin_endpoint_stream_policy(
    api_format: &str,
    config: Option<&serde_json::Value>,
) -> Result<(), String> {
    if !aether_ai_formats::api_format_alias_matches(api_format, "openai:search") {
        return Ok(());
    }
    let requested = config
        .and_then(serde_json::Value::as_object)
        .and_then(|config| {
            config
                .get("upstream_stream_policy")
                .or_else(|| config.get("upstreamStreamPolicy"))
                .or_else(|| config.get("upstream_stream"))
        });
    if requested.is_some_and(admin_requested_force_stream) {
        return Err("OpenAI Search 端点仅支持非流式上游请求".to_string());
    }
    Ok(())
}

/// "Did the client ask for streaming?" — `true` only for the force-stream spellings.
///
/// `force_stream` / `stream` / `sse` / `true` / `1` / `yes` ask for streaming, every other string
/// or bool does not, and of the numbers only the integer `1` does;
/// `validate_admin_endpoint_stream_policy` refuses OpenAI Search on that `true`. The shared
/// `aether_ai_formats` parser covers the same spellings but answers
/// `ForceStream` / `ForceNonStream` / `Auto` and leaves numbers at `Auto` — a different question,
/// so this predicate stays separate on purpose.
fn admin_requested_force_stream(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Bool(value) => *value,
        serde_json::Value::String(value) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "force_stream" | "stream" | "sse" | "true" | "1" | "yes"
        ),
        serde_json::Value::Number(value) => value.as_i64() == Some(1),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::validate_admin_endpoint_stream_policy;

    #[test]
    fn search_endpoint_rejects_explicit_streaming_policy_for_all_config_keys() {
        for (api_format, key, value) in [
            (
                "openai:search",
                "upstream_stream_policy",
                json!("force_stream"),
            ),
            ("openai:search", "upstreamStreamPolicy", json!(true)),
            ("/v1/alpha/search", "upstream_stream", json!("sse")),
        ] {
            let config = json!({(key): value});
            assert!(validate_admin_endpoint_stream_policy(api_format, Some(&config),).is_err());
        }
    }

    #[test]
    fn search_endpoint_accepts_non_streaming_and_unrelated_config() {
        assert!(validate_admin_endpoint_stream_policy(
            "openai:search",
            Some(&json!({"upstream_stream_policy": "force_non_stream"})),
        )
        .is_ok());
        assert!(validate_admin_endpoint_stream_policy(
            "openai:responses",
            Some(&json!({"upstream_stream_policy": "force_stream"})),
        )
        .is_ok());
    }
}
