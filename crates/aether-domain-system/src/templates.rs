//! `/api/admin/system/email-templates/**`.
//!
//! Moved from `handlers/admin/request/system/templates.rs`: the five `AppState`
//! methods there were `Deref`-reachable by exactly one caller — the routes in
//! [`crate::system_routes`] — so they became free functions over the host.

use std::collections::BTreeMap;

use aether_admin_api::AdminAppState;
use aether_domain_values::system::{
    admin_email_template_not_found_error, build_admin_email_template_preview_payload,
    build_admin_email_template_reset_payload, build_admin_email_template_saved_payload,
    build_admin_email_templates_payload as build_admin_email_templates_payload_value,
    parse_admin_email_template_preview_payload, parse_admin_email_template_update,
};
use aether_contracts::ContractError;
use aether_gateway_handler_support::email_templates::{
    admin_email_template_definition, admin_email_template_html_key,
    admin_email_template_subject_key, read_admin_email_template_payload,
    render_admin_email_template_html,
};
use aether_system_config::system_config_string;
use axum::body::Bytes;
use axum::http;

use crate::host::SystemHost;

pub async fn build_admin_email_templates_payload<H: SystemHost>(
    state: &AdminAppState<'_, H>,
) -> Result<serde_json::Value, ContractError> {
    let mut templates = Vec::new();
    for template_type in ["verification", "password_reset"] {
        if let Some(payload) = read_admin_email_template_payload(state.app(), template_type).await?
        {
            let mut payload = payload;
            if let Some(object) = payload.as_object_mut() {
                object.remove("default_subject");
                object.remove("default_html");
            }
            templates.push(payload);
        }
    }

    Ok(build_admin_email_templates_payload_value(templates))
}

pub async fn build_admin_email_template_payload<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    template_type: &str,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    let Some(payload) = read_admin_email_template_payload(state.app(), template_type).await? else {
        return Ok(Err(admin_email_template_not_found_error(template_type)));
    };
    Ok(Ok(payload))
}

pub async fn apply_admin_email_template_update<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    template_type: &str,
    request_body: &Bytes,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    let Some(definition) = admin_email_template_definition(template_type) else {
        return Ok(Err(admin_email_template_not_found_error(template_type)));
    };
    let update = match parse_admin_email_template_update(request_body) {
        Ok(update) => update,
        Err(err) => return Ok(Err(err)),
    };

    let subject_key = admin_email_template_subject_key(definition.template_type);
    let html_key = admin_email_template_html_key(definition.template_type);

    if let Some(subject) = update.subject {
        if subject.is_empty() {
            let _ = state.delete_system_config_value(&subject_key).await?;
        } else {
            let _ = state
                .upsert_system_config_json_value(&subject_key, &serde_json::json!(subject), None)
                .await?;
        }
    }

    if let Some(html) = update.html {
        if html.is_empty() {
            let _ = state.delete_system_config_value(&html_key).await?;
        } else {
            let _ = state
                .upsert_system_config_json_value(&html_key, &serde_json::json!(html), None)
                .await?;
        }
    }

    Ok(Ok(build_admin_email_template_saved_payload()))
}

pub async fn preview_admin_email_template<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    template_type: &str,
    request_body: Option<&Bytes>,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    let Some(definition) = admin_email_template_definition(template_type) else {
        return Ok(Err(admin_email_template_not_found_error(template_type)));
    };

    let payload = match parse_admin_email_template_preview_payload(
        request_body.map(|bytes| bytes.as_ref()),
    ) {
        Ok(payload) => payload,
        Err(err) => return Ok(Err(err)),
    };

    let resolved = read_admin_email_template_payload(state.app(), definition.template_type)
        .await?
        .expect("validated template type should exist");
    let resolved_html = resolved["html"].as_str().unwrap_or(definition.default_html);
    let html = payload
        .get("html")
        .and_then(|value| value.as_str())
        .filter(|value| !value.is_empty())
        .unwrap_or(resolved_html);

    let email_app_name = state.read_system_config_value("email_app_name").await?;
    let smtp_from_name = state.read_system_config_value("smtp_from_name").await?;
    let app_name = system_config_string(email_app_name.as_ref())
        .or_else(|| system_config_string(smtp_from_name.as_ref()))
        .unwrap_or_else(|| "Aether".to_string());

    let mut defaults = BTreeMap::new();
    defaults.insert("app_name".to_string(), app_name);
    defaults.insert("code".to_string(), "123456".to_string());
    defaults.insert("expire_minutes".to_string(), "30".to_string());
    defaults.insert("email".to_string(), "example@example.com".to_string());
    defaults.insert(
        "reset_link".to_string(),
        "https://example.com/reset?token=abc123".to_string(),
    );

    let preview_variables = definition
        .variables
        .iter()
        .map(|key| {
            let value = payload
                .get(*key)
                .map(|value| match value {
                    serde_json::Value::String(value) => value.clone(),
                    serde_json::Value::Null => "None".to_string(),
                    _ => value.to_string(),
                })
                .or_else(|| defaults.get(*key).cloned())
                .unwrap_or_else(|| format!("{{{{{key}}}}}"));
            ((*key).to_string(), value)
        })
        .collect::<BTreeMap<_, _>>();

    let rendered_html = render_admin_email_template_html(html, &preview_variables)?;

    Ok(Ok(build_admin_email_template_preview_payload(
        rendered_html,
        preview_variables,
    )))
}

pub async fn reset_admin_email_template<H: SystemHost>(
    state: &AdminAppState<'_, H>,
    template_type: &str,
) -> Result<Result<serde_json::Value, (http::StatusCode, serde_json::Value)>, ContractError> {
    let Some(definition) = admin_email_template_definition(template_type) else {
        return Ok(Err(admin_email_template_not_found_error(template_type)));
    };

    let _ = state
        .delete_system_config_value(&admin_email_template_subject_key(definition.template_type))
        .await?;
    let _ = state
        .delete_system_config_value(&admin_email_template_html_key(definition.template_type))
        .await?;

    Ok(Ok(build_admin_email_template_reset_payload(
        definition.template_type,
        definition.name,
        definition.default_subject,
        definition.default_html,
    )))
}
