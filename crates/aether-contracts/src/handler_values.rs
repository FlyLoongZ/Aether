//! Pure value coercion shared by the gateway handlers.
//!
//! Every item here must stay **non-`async`, state-free, I/O-free and
//! environment-free**. `aether-contracts` is the leaf crate of the workspace,
//! so anything that needs `AppState`, a database handle, a request context or
//! `std::env` belongs in the layer that owns that state, not here.
//!
//! Several layers share these rules, so no caller keeps a private near-copy.
//! Timestamp rendering is deliberately NOT here: it lives in `unix_time`,
//! where the unit is part of the type.

use std::collections::BTreeSet;
use std::net::IpAddr;

use serde_json::{Map, Value};

// ---------------------------------------------------------------------------
// System-config value coercion
// ---------------------------------------------------------------------------

/// Coerce a raw system-config value into a boolean.
///
/// Missing, null and unparsable values fall back to `default`. Pass `false` for
/// a feature flag: then a malformed row cannot turn the feature on.
pub fn system_config_bool(value: Option<&serde_json::Value>, default: bool) -> bool {
    match value {
        Some(serde_json::Value::Bool(value)) => *value,
        Some(serde_json::Value::Number(value)) => {
            value.as_i64().map(|value| value != 0).unwrap_or(default)
        }
        Some(serde_json::Value::String(value)) => {
            match value.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => true,
                "false" | "0" | "no" | "off" => false,
                _ => default,
            }
        }
        _ => default,
    }
}

/// Reads a non-blank trimmed string out of an optional JSON value.
///
/// The neutral name lets callers outside the system-config modules reuse it.
/// `system_config_string` is a thin alias.
pub fn json_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

/// Coerce a raw system-config value into a trimmed, non-empty string.
///
/// States the value's provenance at the call site. Delegates to [`json_string`].
pub fn system_config_string(value: Option<&serde_json::Value>) -> Option<String> {
    json_string(value)
}

// ---------------------------------------------------------------------------
// JSON / IP-rule normalization
// ---------------------------------------------------------------------------

/// Trim, drop empties and de-duplicate a string list.
pub fn normalize_string_list(values: Option<Vec<String>>) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for value in values.into_iter().flatten() {
        let trimmed = value.trim();
        if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
            continue;
        }
        out.push(trimmed.to_string());
    }
    (!out.is_empty()).then_some(out)
}

pub fn normalize_json_object(
    value: Option<serde_json::Value>,
    field_name: &str,
) -> Result<Option<serde_json::Value>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Object(map) if map.is_empty() => Ok(None),
        serde_json::Value::Object(map) => Ok(Some(serde_json::Value::Object(map))),
        _ => Err(format!("{field_name} 必须是 JSON 对象")),
    }
}

pub fn normalize_json_array(
    value: Option<serde_json::Value>,
    field_name: &str,
) -> Result<Option<serde_json::Value>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Array(items) if items.is_empty() => Ok(None),
        serde_json::Value::Array(items) => Ok(Some(serde_json::Value::Array(items))),
        _ => Err(format!("{field_name} 必须是 JSON 数组")),
    }
}

pub fn normalize_feature_settings(value: Option<Value>) -> Result<Option<Value>, String> {
    let Some(mut value) = value else {
        return Ok(None);
    };
    match value {
        Value::Null => Ok(None),
        Value::Object(ref mut settings) => {
            normalize_chat_pii_redaction_feature_settings(settings)?;
            normalize_notification_push_service_feature_settings(settings)?;
            if settings.is_empty() {
                Ok(None)
            } else {
                Ok(Some(value))
            }
        }
        _ => Err("feature_settings 必须是对象".to_string()),
    }
}

pub fn normalize_user_self_feature_settings_update(
    value: Option<Value>,
    current: Option<Value>,
) -> Result<Option<Value>, String> {
    let mut normalized = normalize_feature_settings(value)?;
    let current_notification_push_service = current
        .and_then(|value| match value {
            Value::Object(mut settings) => settings.remove("notification_push_service"),
            _ => None,
        })
        .and_then(|value| {
            let mut wrapper = Map::new();
            wrapper.insert("notification_push_service".to_string(), value);
            normalize_notification_push_service_feature_settings(&mut wrapper)
                .ok()
                .and_then(|_| wrapper.remove("notification_push_service"))
        });

    match (&mut normalized, current_notification_push_service) {
        (Some(Value::Object(settings)), Some(value)) => {
            settings.insert("notification_push_service".to_string(), value);
        }
        (Some(Value::Object(settings)), None) => {
            settings.remove("notification_push_service");
        }
        (None, Some(value)) => {
            let mut settings = Map::new();
            settings.insert("notification_push_service".to_string(), value);
            normalized = Some(Value::Object(settings));
        }
        _ => {}
    }
    Ok(normalized)
}

pub fn normalize_ip_rules(values: Option<Vec<String>>) -> Result<Option<Vec<String>>, String> {
    let Some(values) = values else {
        return Ok(None);
    };
    let mut normalized = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, raw) in values.into_iter().enumerate() {
        let rule = normalize_ip_rule(raw.trim())
            .map_err(|detail| format!("{detail}（第 {} 项）", index + 1))?;
        if seen.insert(rule.clone()) {
            normalized.push(rule);
        }
    }
    Ok((!normalized.is_empty()).then_some(normalized))
}

pub fn parse_json_ip_rules(value: Option<&Value>) -> Result<Option<Value>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value {
        Value::Null => Ok(None),
        Value::Array(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                let Some(value) = item.as_str() else {
                    return Err("IP 限制规则必须是字符串数组".to_string());
                };
                values.push(value.to_string());
            }
            Ok(normalize_ip_rules(Some(values))?.map(|rules| serde_json::json!(rules)))
        }
        _ => Err("IP 限制规则必须是字符串数组".to_string()),
    }
}

pub fn ip_rules_allow(rules: Option<&[String]>, remote_ip: IpAddr) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }

    let mut has_allow_rule = false;
    let mut matched_allow_rule = false;
    for raw in rules {
        let rule = raw.trim();
        if rule.is_empty() {
            return false;
        }
        let (deny, pattern) = match rule.strip_prefix('!') {
            Some(pattern) => (true, pattern.trim()),
            None => (false, rule),
        };
        if pattern.is_empty() || !valid_ip_rule_pattern(pattern) {
            return false;
        }
        let matched = ip_rule_pattern_matches(pattern, remote_ip);
        if deny && matched {
            return false;
        }
        if !deny {
            has_allow_rule = true;
            if matched {
                matched_allow_rule = true;
            }
        }
    }

    if has_allow_rule {
        matched_allow_rule
    } else {
        true
    }
}

pub fn json_ip_rules_allow(value: Option<&Value>, remote_ip: IpAddr) -> bool {
    let Some(value) = value else {
        return true;
    };
    if value.is_null() {
        return false;
    }
    let Some(items) = value.as_array() else {
        return false;
    };
    if items.is_empty() {
        return false;
    }
    let mut rules = Vec::with_capacity(items.len());
    for item in items {
        let Some(rule) = item.as_str() else {
            return false;
        };
        rules.push(rule.to_string());
    }
    ip_rules_allow(Some(&rules), remote_ip)
}

fn normalize_ip_rule(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("IP 限制规则不能为空".to_string());
    }
    let (deny, pattern) = match raw.strip_prefix('!') {
        Some(pattern) => (true, pattern.trim()),
        None => (false, raw),
    };
    if pattern.is_empty() {
        return Err("IP 限制规则不能为空".to_string());
    }
    if !valid_ip_rule_pattern(pattern) {
        return Err(format!("无效的 IP 限制规则: {raw}"));
    }
    if deny {
        Ok(format!("!{pattern}"))
    } else {
        Ok(pattern.to_string())
    }
}

fn valid_ip_rule_pattern(pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if pattern.parse::<IpAddr>().is_ok() {
        return true;
    }
    if valid_cidr_pattern(pattern) {
        return true;
    }
    valid_ipv4_wildcard_pattern(pattern)
}

fn valid_cidr_pattern(pattern: &str) -> bool {
    let Some((host, prefix)) = pattern.split_once('/') else {
        return false;
    };
    let Ok(ip) = host.trim().parse::<IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix.trim().parse::<u8>() else {
        return false;
    };
    match ip {
        IpAddr::V4(_) => prefix <= 32,
        IpAddr::V6(_) => prefix <= 128,
    }
}

fn valid_ipv4_wildcard_pattern(pattern: &str) -> bool {
    if !pattern.contains('*') {
        return false;
    }
    let parts = pattern.split('.').collect::<Vec<_>>();
    parts.len() == 4
        && parts
            .iter()
            .all(|part| *part == "*" || part.parse::<u8>().is_ok())
}

pub fn ip_rule_pattern_matches(pattern: &str, remote_ip: IpAddr) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Ok(ip) = pattern.parse::<IpAddr>() {
        return ip == remote_ip;
    }
    if ipv4_wildcard_matches(pattern, remote_ip) {
        return true;
    }
    let Some((network, prefix)) = pattern.split_once('/') else {
        return false;
    };
    let Ok(prefix) = prefix.trim().parse::<u8>() else {
        return false;
    };
    match (network.trim().parse::<IpAddr>(), remote_ip) {
        (Ok(IpAddr::V4(network)), IpAddr::V4(remote)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            (u32::from(network) & mask) == (u32::from(remote) & mask)
        }
        (Ok(IpAddr::V6(network)), IpAddr::V6(remote)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0
            } else {
                u128::MAX << (128 - prefix)
            };
            (u128::from(network) & mask) == (u128::from(remote) & mask)
        }
        _ => false,
    }
}

fn ipv4_wildcard_matches(pattern: &str, remote_ip: IpAddr) -> bool {
    let IpAddr::V4(remote_ip) = remote_ip else {
        return false;
    };
    if !valid_ipv4_wildcard_pattern(pattern) {
        return false;
    }
    pattern
        .split('.')
        .zip(remote_ip.octets())
        .all(|(pattern_part, remote_part)| {
            pattern_part == "*" || pattern_part.parse::<u8>() == Ok(remote_part)
        })
}

pub fn deserialize_optional_json_patch<'de, D>(
    deserializer: D,
) -> Result<Option<Option<Value>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <Option<Value> as serde::Deserialize>::deserialize(deserializer).map(Some)
}

pub fn deserialize_optional_string_list_patch<'de, D>(
    deserializer: D,
) -> Result<Option<Option<Vec<String>>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <Option<Vec<String>> as serde::Deserialize>::deserialize(deserializer).map(Some)
}

fn normalize_chat_pii_redaction_feature_settings(
    settings: &mut Map<String, Value>,
) -> Result<(), String> {
    let Some(value) = settings.get_mut("chat_pii_redaction") else {
        return Ok(());
    };
    match value {
        Value::Null => {
            settings.remove("chat_pii_redaction");
            Ok(())
        }
        Value::Object(feature) => {
            normalize_chat_pii_redaction_feature_object(feature)?;
            if feature.is_empty() {
                settings.remove("chat_pii_redaction");
            }
            Ok(())
        }
        _ => Err("chat_pii_redaction 必须是对象".to_string()),
    }
}

fn normalize_chat_pii_redaction_feature_object(
    feature: &mut Map<String, Value>,
) -> Result<(), String> {
    feature.remove("inject_model_instruction");
    {
        let key = "enabled";
        if let Some(value) = feature.get(key) {
            if !value.is_boolean() {
                return Err(format!("chat_pii_redaction.{key} 必须是布尔值"));
            }
        }
    }
    Ok(())
}

fn normalize_notification_push_service_feature_settings(
    settings: &mut Map<String, Value>,
) -> Result<(), String> {
    let Some(value) = settings.get_mut("notification_push_service") else {
        return Ok(());
    };
    match value {
        Value::Null => {
            settings.remove("notification_push_service");
            Ok(())
        }
        Value::Object(feature) => {
            normalize_notification_push_service_feature_object(feature)?;
            if feature.is_empty() {
                settings.remove("notification_push_service");
            }
            Ok(())
        }
        _ => Err("notification_push_service 必须是对象".to_string()),
    }
}

fn normalize_notification_push_service_feature_object(
    feature: &mut Map<String, Value>,
) -> Result<(), String> {
    {
        let key = "enabled";
        if let Some(value) = feature.get(key) {
            if !value.is_boolean() {
                return Err(format!("notification_push_service.{key} 必须是布尔值"));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Query-string and timestamp coercion
// ---------------------------------------------------------------------------

pub fn security_log_url_origin(value: &str) -> String {
    let Ok(parsed) = url::Url::parse(value.trim()) else {
        return "-".to_string();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return "-".to_string();
    }
    let Some(host) = parsed.host_str() else {
        return "-".to_string();
    };
    match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    }
}

/// Normalize an admin-entered base URL into the stored form.
///
/// The rule is shared by the admin provider endpoints, the public catalogue and
/// the system importer: the console shows these messages next to the input they
/// came from, so there must be exactly one implementation of the text.
pub fn normalize_admin_base_url(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return Err("base_url 不能为空".to_string());
    }
    let mut parsed = url::Url::parse(trimmed).map_err(|_| "base_url 不是有效 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("URL 必须以 http:// 或 https:// 开头".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("base_url 必须包含有效主机".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("base_url 不允许包含用户名或密码".to_string());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("base_url 不允许包含查询参数或片段".to_string());
    }
    parsed.set_query(None);
    parsed.set_fragment(None);
    let normalized = parsed.to_string();
    Ok(normalized.trim_end_matches('/').to_string())
}

pub fn query_param_bool(query: Option<&str>, key: &str, default: bool) -> bool {
    let Some(query) = query else {
        return default;
    };
    for (entry_key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if entry_key == key {
            let normalized = value.trim().to_ascii_lowercase();
            return matches!(normalized.as_str(), "1" | "true" | "yes" | "on");
        }
    }
    default
}

pub fn query_param_optional_bool(query: Option<&str>, key: &str) -> Option<bool> {
    let query = query?;
    for (entry_key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if entry_key == key {
            let normalized = value.trim().to_ascii_lowercase();
            return match normalized.as_str() {
                "1" | "true" | "yes" | "on" => Some(true),
                "0" | "false" | "no" | "off" => Some(false),
                _ => None,
            };
        }
    }
    None
}

pub fn query_param_value(query: Option<&str>, key: &str) -> Option<String> {
    let query = query?;
    for (entry_key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if entry_key == key {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub fn json_string_list(value: Option<&serde_json::Value>) -> Vec<String> {
    value
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(ToOwned::to_owned)
        .collect()
}

// ---------------------------------------------------------------------------
// Payment currency conversion
// ---------------------------------------------------------------------------

/// Normalize a payment currency at an external payment boundary.
///
/// Payment-order storage uses a three-character ISO-style code. Keep the
/// boundary narrow so adapters and providers cannot truncate it differently.
pub fn normalize_payment_currency(value: &str, field: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.len() != 3 || !trimmed.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return Err(format!("{field} must be a 3-letter currency code"));
    }
    Ok(trimmed.to_ascii_uppercase())
}

/// Return the exchange rate to persist and settle with.
/// USD is the canonical accounting currency, so a configured conversion rate
/// must never be applied to USD checkouts.
pub fn effective_payment_exchange_rate(
    pay_currency: &str,
    configured_rate: f64,
) -> Result<f64, String> {
    let currency = normalize_payment_currency(pay_currency, "pay_currency")?;
    if !configured_rate.is_finite() || configured_rate <= 0.0 {
        return Err("usd_exchange_rate must be finite and positive".to_string());
    }
    Ok(if currency == "USD" {
        1.0
    } else {
        configured_rate
    })
}

pub fn stripe_minor_unit_multiplier(currency: &str) -> f64 {
    match currency.trim().to_ascii_lowercase().as_str() {
        "bif" | "clp" | "djf" | "gnf" | "jpy" | "kmf" | "krw" | "mga" | "pyg" | "rwf" | "ugx"
        | "vnd" | "vuv" | "xaf" | "xof" | "xpf" => 1.0,
        "bhd" | "jod" | "kwd" | "omr" | "tnd" => 1_000.0,
        _ => 100.0,
    }
}

pub fn stripe_amount_to_minor(amount_major: f64, currency: &str) -> Option<i64> {
    let amount_minor = (amount_major * stripe_minor_unit_multiplier(currency)).round();
    if !amount_minor.is_finite() || amount_minor <= 0.0 || amount_minor >= i64::MAX as f64 {
        return None;
    }
    Some(amount_minor as i64)
}

pub fn stripe_amount_to_major(amount_minor: i64, currency: &str) -> f64 {
    amount_minor as f64 / stripe_minor_unit_multiplier(currency)
}

// ---------------------------------------------------------------------------
// Payment-gateway config JSON projection
// HTTPS-URL validators live in the app: they call
// `aether_http::is_private_or_reserved_ip`.
// ---------------------------------------------------------------------------

const REFUND_ENABLED_KEY: &str = "refund_enabled";
const ALLOW_USER_REFUND_KEY: &str = "allow_user_refund";

fn json_bool(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(value)) => value.as_u64().is_some_and(|value| value != 0),
        Some(Value::String(value)) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        _ => false,
    }
}

pub fn payment_gateway_channels_json(value: &Value) -> Value {
    value
        .as_object()
        .and_then(|object| object.get("channels"))
        .cloned()
        .unwrap_or_else(|| value.clone())
}

pub fn payment_gateway_config_json(value: &Value) -> Value {
    value
        .as_object()
        .and_then(|object| object.get("config"))
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}))
}

pub fn payment_gateway_secret_keys_json(value: &Value) -> Value {
    value
        .as_object()
        .and_then(|object| object.get("secret_keys"))
        .cloned()
        .unwrap_or_else(|| serde_json::json!([]))
}

pub fn payment_gateway_refund_enabled(value: &Value) -> bool {
    json_bool(
        value
            .as_object()
            .and_then(|object| object.get(REFUND_ENABLED_KEY)),
    )
}

pub fn payment_gateway_allow_user_refund(value: &Value) -> bool {
    payment_gateway_refund_enabled(value)
        && json_bool(
            value
                .as_object()
                .and_then(|object| object.get(ALLOW_USER_REFUND_KEY)),
        )
}

pub fn payment_gateway_channels_config_json(
    channels: Value,
    config: Value,
    secret_keys: Value,
    refund_enabled: bool,
    allow_user_refund: bool,
) -> Value {
    serde_json::json!({
        "channels": channels,
        "config": config,
        "secret_keys": secret_keys,
        "refund_enabled": refund_enabled,
        "allow_user_refund": refund_enabled && allow_user_refund,
    })
}

pub fn payment_gateway_provider_for_payment_method(payment_method: &str) -> Option<&'static str> {
    match payment_method.trim().to_ascii_lowercase().as_str() {
        "epay" => Some("epay"),
        "alipay" => Some("alipay"),
        "wxpay" => Some("wxpay"),
        "stripe" => Some("stripe"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Timeline sampling
// ---------------------------------------------------------------------------

/// Sample chronologically sorted points by index, keeping both ends of the window.
/// If only one point fits, prefer the latest point.
pub fn sample_interval_timeline<T>(items: Vec<T>, limit: usize) -> Vec<T> {
    if items.len() <= limit {
        return items;
    }
    if limit == 0 {
        return Vec::new();
    }
    if limit == 1 {
        return items.into_iter().last().into_iter().collect();
    }

    let last_index = (items.len() - 1) as u128;
    let last_sample = (limit - 1) as u128;
    let mut sample = 0u128;
    items
        .into_iter()
        .enumerate()
        .filter_map(|(index, item)| {
            if index as u128 == sample * last_index / last_sample {
                sample += 1;
                Some(item)
            } else {
                None
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Secret display masking and input limits
// ---------------------------------------------------------------------------

pub fn masked_secret_display(
    value: &str,
    preferred_prefix_chars: usize,
    preferred_suffix_chars: usize,
    separator: &str,
) -> String {
    let char_count = value.chars().count();
    if char_count <= 4 {
        return "***".to_string();
    }

    // Never reveal more than half of a short secret. For normal generated keys,
    // the preferred prefix/suffix remains stable while a meaningful middle
    // section is always hidden.
    let visible_budget =
        (char_count / 2).min(preferred_prefix_chars.saturating_add(preferred_suffix_chars));
    if visible_budget == 0 {
        return "***".to_string();
    }
    let suffix_chars = preferred_suffix_chars.min(visible_budget / 2);
    let prefix_chars = preferred_prefix_chars.min(visible_budget.saturating_sub(suffix_chars));
    if prefix_chars == 0 && suffix_chars == 0 {
        return "***".to_string();
    }

    let prefix = value.chars().take(prefix_chars).collect::<String>();
    let suffix = value
        .chars()
        .skip(char_count.saturating_sub(suffix_chars))
        .collect::<String>();
    format!("{prefix}{separator}{suffix}")
}

pub fn normalize_optional_api_key_concurrent_limit(
    value: Option<i32>,
) -> Result<Option<i32>, String> {
    if value.is_some_and(|limit| limit < 0) {
        return Err("concurrent_limit 必须是非负整数".to_string());
    }
    Ok(value)
}

const MAX_STRIPE_CLIENT_SECRET_BYTES: usize = 1024;

pub fn normalize_stripe_client_secret(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()
        && value.len() <= MAX_STRIPE_CLIENT_SECRET_BYTES
        && value.starts_with("pi_")
        && value.contains("_secret_")
        && !value.chars().any(char::is_control))
    .then_some(value)
}

// ---------------------------------------------------------------------------
// Provider-Ops credential field classification
// Envelope sealing lives in the app: it needs `AppState` and `aether_crypto`.
// ---------------------------------------------------------------------------

pub const PROVIDER_OPS_PERSISTENT_SECRET_FIELDS: &[&str] = &[
    "api_key",
    "password",
    "refresh_token",
    "session_token",
    "session_cookie",
    "token_cookie",
    "auth_cookie",
    "cookie_string",
    "cookie",
];
pub const PROVIDER_OPS_TRANSIENT_SECRET_FIELDS: &[&str] = &["_cached_access_token"];
pub const PROVIDER_OPS_TRANSIENT_METADATA_FIELDS: &[&str] = &["_cached_token_expires_at"];

pub fn provider_ops_credential_field_is_secret(field: &str) -> bool {
    PROVIDER_OPS_PERSISTENT_SECRET_FIELDS.contains(&field)
        || PROVIDER_OPS_TRANSIENT_SECRET_FIELDS.contains(&field)
}

#[cfg(test)]
mod normalize_admin_base_url_tests {
    use super::normalize_admin_base_url;

    #[test]
    fn rejects_embedded_credentials_and_hidden_suffixes() {
        for value in [
            "https://user:password@api.example.test/v1",
            "https://api.example.test/v1?key=secret",
            "https://api.example.test/v1#secret",
            "http://user:password@api.example.test/v1",
            "http://api.example.test/v1?key=secret",
            "http://api.example.test/v1#secret",
            "ftp://api.example.test/v1",
            "file:///v1",
            "api.example.test/v1",
            "",
            "https://",
            "http://",
            "https://api.example.test:invalid/v1",
        ] {
            assert!(normalize_admin_base_url(value).is_err(), "accepted {value}");
        }
    }

    #[test]
    fn accepts_remote_http_hosts() {
        for (raw_url, expected) in [
            (
                " HTTP://API.EXAMPLE.TEST:8080/v1/ ",
                "http://api.example.test:8080/v1",
            ),
            ("http://8.8.8.8:8080/v1/", "http://8.8.8.8:8080/v1"),
            ("http://10.0.0.1:8080/v1/", "http://10.0.0.1:8080/v1"),
            (
                "http://[2606:4700:4700::1111]:8080/v1/",
                "http://[2606:4700:4700::1111]:8080/v1",
            ),
        ] {
            assert_eq!(
                normalize_admin_base_url(raw_url).expect("HTTP base URL should be accepted"),
                expected,
            );
        }
    }

    #[test]
    fn is_parsed_and_normalized() {
        assert_eq!(
            normalize_admin_base_url(" HTTPS://API.EXAMPLE.TEST/v1/ ").expect("valid base URL"),
            "https://api.example.test/v1"
        );
        assert_eq!(
            normalize_admin_base_url("http://127.0.0.1:18181/v1/")
                .expect("literal loopback HTTP should remain available"),
            "http://127.0.0.1:18181/v1"
        );
        assert_eq!(
            normalize_admin_base_url("http://[::1]:18181/v1/")
                .expect("IPv6 loopback HTTP should remain available"),
            "http://[::1]:18181/v1"
        );
    }
}
