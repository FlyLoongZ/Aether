use super::*;

pub(crate) fn current_unix_secs_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub(crate) fn enabled_pool_presets(
    pool_config: &AdminProviderPoolConfig,
) -> impl Iterator<Item = &str> {
    pool_config
        .scheduling_presets
        .iter()
        .filter(|item| item.enabled)
        .map(|item| item.preset.as_str())
}

pub(crate) fn should_touch_lru(pool_config: &AdminProviderPoolConfig) -> bool {
    pool_config.lru_enabled || enabled_pool_presets(pool_config).next().is_some()
}

pub(crate) fn should_record_latency(pool_config: &AdminProviderPoolConfig) -> bool {
    enabled_pool_presets(pool_config).any(|preset| !preset.eq_ignore_ascii_case("lru"))
}

pub(crate) fn oauth_cache_key(key_id: &str) -> String {
    format!("provider_oauth_token_cache:{key_id}")
}

pub(crate) fn parse_retry_after_seconds(headers: Option<&BTreeMap<String, String>>) -> Option<u64> {
    let raw = headers.and_then(|headers| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("retry-after"))
            .map(|(_, value)| value.trim())
            .filter(|value| !value.is_empty())
    })?;
    let seconds = raw.parse::<u64>().ok()?;
    Some(seconds.clamp(1, MAX_POOL_COOLDOWN_SECONDS))
}

pub(crate) fn parse_google_quota_duration_seconds(raw: &serde_json::Value) -> Option<u64> {
    match raw {
        serde_json::Value::Number(number) => {
            let seconds = number.as_f64()?;
            Some((seconds.max(1.0).floor() as u64).max(1))
        }
        serde_json::Value::String(text) => {
            let trimmed = text.trim().to_ascii_lowercase();
            if trimmed.is_empty() {
                return None;
            }
            let regex = Regex::new(r"(\d+(?:\.\d+)?)([dhms])").ok()?;
            let mut total_seconds = 0.0;
            let mut matched = false;
            for capture in regex.captures_iter(&trimmed) {
                let amount = capture.get(1)?.as_str().parse::<f64>().ok()?;
                let unit = capture.get(2)?.as_str();
                matched = true;
                total_seconds += match unit {
                    "d" => amount * 86_400.0,
                    "h" => amount * 3_600.0,
                    "m" => amount * 60.0,
                    "s" => amount,
                    _ => 0.0,
                };
            }
            matched.then(|| (total_seconds.max(1.0).floor() as u64).max(1))
        }
        _ => None,
    }
}

pub(crate) fn parse_google_quota_cooldown_seconds_at(
    error_body: Option<&str>,
    now_unix_secs: u64,
) -> Option<u64> {
    let error_body = error_body
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    let payload = serde_json::from_str::<serde_json::Value>(error_body).ok()?;
    let error = payload.get("error")?.as_object()?;

    if let Some(details) = error.get("details").and_then(serde_json::Value::as_array) {
        for detail in details {
            let Some(metadata) = detail
                .get("metadata")
                .and_then(serde_json::Value::as_object)
            else {
                continue;
            };

            if let Some(reset_at_text) = metadata
                .get("quotaResetTimeStamp")
                .or_else(|| metadata.get("quotaResetTimestamp"))
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(reset_at_text) {
                    let reset_at = parsed.timestamp().max(0) as u64;
                    return Some(reset_at.saturating_sub(now_unix_secs).max(1));
                }
            }

            if let Some(delay) = metadata
                .get("quotaResetDelay")
                .and_then(parse_google_quota_duration_seconds)
            {
                return Some(delay.max(1));
            }
        }
    }

    let message = error
        .get("message")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    let regex = Regex::new(r"(?i)reset after\s+([^.,;]+)").ok()?;
    let capture = regex.captures(message)?;
    parse_google_quota_duration_seconds(&serde_json::Value::String(
        capture.get(1)?.as_str().to_string(),
    ))
}

pub(crate) fn parse_google_quota_cooldown_seconds(error_body: Option<&str>) -> Option<u64> {
    let now_unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    parse_google_quota_cooldown_seconds_at(error_body, now_unix_secs)
}

pub(crate) fn extract_error_message(error_body: Option<&str>) -> String {
    let Some(error_body) = error_body.map(str::trim).filter(|value| !value.is_empty()) else {
        return String::new();
    };

    serde_json::from_str::<serde_json::Value>(error_body)
        .ok()
        .and_then(|value| {
            value
                .as_object()
                .and_then(|object| object.get("error").or_else(|| object.get("message")))
                .and_then(|error| match error {
                    serde_json::Value::Object(object) => {
                        first_error_text(object, &["message", "detail", "reason", "code", "status"])
                    }
                    serde_json::Value::String(text) => Some(text.clone()),
                    _ => None,
                })
        })
        .unwrap_or_else(|| error_body.chars().take(500).collect())
}

pub(crate) fn first_error_text(
    object: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
) -> Option<String> {
    keys.iter().find_map(|key| {
        let text = object.get(*key).and_then(|value| match value {
            serde_json::Value::String(text) => Some(text.trim().to_string()),
            serde_json::Value::Number(number) => Some(number.to_string()),
            _ => None,
        })?;
        (!text.is_empty()).then_some(text)
    })
}

pub fn admin_provider_pool_key_terminal_error_reason(
    status_code: u16,
    error_body: Option<&str>,
) -> Option<String> {
    let error_message = extract_error_message(error_body).to_ascii_lowercase();
    if let Some(pattern) = WORKSPACE_DISABLE_PATTERNS
        .iter()
        .find(|pattern| error_message.contains(**pattern))
    {
        return Some(format!("workspace_deactivated_{status_code}:{pattern}"));
    }

    match status_code {
        401 if ACCOUNT_DISABLE_PATTERNS
            .iter()
            .any(|pattern| error_message.contains(pattern)) =>
        {
            Some("account_deactivated_401".to_string())
        }
        402 => Some("payment_required_402".to_string()),
        403 if FORBIDDEN_ACCOUNT_PATTERNS
            .iter()
            .any(|pattern| error_message.contains(pattern)) =>
        {
            Some("forbidden_403".to_string())
        }
        400 => ACCOUNT_DISABLE_PATTERNS
            .iter()
            .find(|pattern| error_message.contains(**pattern))
            .map(|pattern| format!("account_disabled_400:{pattern}")),
        423 if FORBIDDEN_ACCOUNT_PATTERNS
            .iter()
            .any(|pattern| error_message.contains(pattern)) =>
        {
            Some("account_locked_423".to_string())
        }
        _ => None,
    }
}

pub(crate) fn resolve_transient_cooldown_ttl(
    status_code: u16,
    retry_after_seconds: Option<u64>,
    pool_config: &AdminProviderPoolConfig,
) -> u64 {
    let configured_cooldown_seconds = if status_code == 429 {
        pool_config.rate_limit_cooldown_seconds
    } else {
        pool_config.overload_cooldown_seconds
    };
    if configured_cooldown_seconds == 0 {
        return 0;
    }
    if matches!(status_code, 429 | 503) {
        if let Some(retry_after_seconds) = retry_after_seconds {
            return retry_after_seconds;
        }
    }
    configured_cooldown_seconds
}

pub(crate) async fn set_pool_cooldown(
    runtime: &RuntimeState,
    provider_id: &str,
    key_id: &str,
    reason: &str,
    ttl_seconds: u64,
) {
    if ttl_seconds == 0 {
        return;
    }
    let ttl_seconds = ttl_seconds.min(MAX_POOL_COOLDOWN_SECONDS);

    if let Err(err) = runtime
        .kv_set(
            &pool_cooldown_key(provider_id, key_id),
            reason.to_string(),
            Some(std::time::Duration::from_secs(ttl_seconds)),
        )
        .await
    {
        warn!(
            "gateway admin provider pool: failed to set cooldown for provider {provider_id} key {key_id}: {:?}",
            err
        );
    }
    let _ = runtime
        .set_add(&pool_cooldown_index_key(provider_id), key_id)
        .await;
    let _ = runtime
        .key_expire(
            &pool_cooldown_index_key(provider_id),
            std::time::Duration::from_secs(ttl_seconds.saturating_add(60)),
        )
        .await;
    spawn_remove_pool_active_probe_member(runtime, provider_id, key_id);
}

pub(crate) fn spawn_remove_pool_active_probe_member(
    runtime: &RuntimeState,
    provider_id: &str,
    key_id: &str,
) {
    let runtime = runtime.clone();
    let provider_id = provider_id.to_string();
    let key_id = key_id.to_string();
    tokio::spawn(async move {
        if let Err(err) = runtime
            .set_remove(
                &admin_provider_pool_quota_probe_active_members_key(&provider_id),
                &key_id,
            )
            .await
        {
            warn!(
                "gateway admin provider pool: failed to remove active probe member for provider {provider_id} key {key_id}: {:?}",
                err
            );
        }
    });
}

pub(crate) async fn invalidate_pool_oauth_cache(runtime: &RuntimeState, key_id: &str) {
    if let Err(err) = runtime.kv_delete(&oauth_cache_key(key_id)).await {
        warn!(
            "gateway admin provider pool: failed to invalidate oauth cache for key {key_id}: {:?}",
            err
        );
    }
}

pub(crate) fn matching_unschedulable_rule<'a>(
    rules: &'a [AdminProviderPoolUnschedulableRule],
    error_message: &str,
) -> Option<&'a AdminProviderPoolUnschedulableRule> {
    rules.iter().find(|rule| {
        let keyword = rule.keyword.trim().to_ascii_lowercase();
        !keyword.is_empty() && error_message.contains(keyword.as_str())
    })
}
