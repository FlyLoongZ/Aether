//! App-side shell for chat PII redaction.
//!
//! The rules, masking and streamed-response restoration live in `aether-privacy`.
//! What stays here is what needs the host: reading the four
//! `module.chat_pii_redaction.*` system-config values, and the single-flight cache
//! refresh that owns an `AppState` clone across a `tokio::spawn`.
//!
//! `aether_privacy::RedactionError` converts once here, so every caller keeps
//! writing `Result<_, GatewayError>`.

use aether_privacy::{
    compile_chat_pii_redaction_runtime_config, ChatPiiRedactionRuntimeConfig,
    ChatPiiRedactionRuntimeConfigCacheHandle, ChatPiiRedactionRuntimeConfigLoadGuard,
    ChatPiiRedactionRuntimeConfigLoadRegistration,
};

use std::sync::Arc;

use serde_json::Value;

use crate::{AppState, GatewayError};

impl From<aether_privacy::RedactionError> for GatewayError {
    fn from(error: aether_privacy::RedactionError) -> Self {
        Self::Internal(error.to_string())
    }
}

pub(crate) async fn read_chat_pii_redaction_runtime_config(
    state: &AppState,
) -> Result<ChatPiiRedactionRuntimeConfig, GatewayError> {
    let cache = Arc::clone(&state.chat_pii_redaction_runtime_config_cache);
    if let Some(value) = cache.get() {
        return Ok(value);
    }
    if let Some(value) = cache.get_stale() {
        if let ChatPiiRedactionRuntimeConfigLoadRegistration::Leader(guard) = cache.register_load()
        {
            spawn_chat_pii_redaction_runtime_config_refresh(state.clone(), cache, guard);
        }
        return Ok(value);
    }

    loop {
        let notified = cache.notified();
        match cache.register_load() {
            ChatPiiRedactionRuntimeConfigLoadRegistration::Bypass => {
                let value = load_chat_pii_redaction_runtime_config(state).await?;
                cache.insert(value.clone());
                return Ok(value);
            }
            ChatPiiRedactionRuntimeConfigLoadRegistration::Follower => {
                notified.await;
                if let Some(value) = cache.get() {
                    return Ok(value);
                }
            }
            ChatPiiRedactionRuntimeConfigLoadRegistration::Leader(_guard) => {
                let generation = _guard.generation();
                let value = load_chat_pii_redaction_runtime_config(state).await?;
                cache.insert_if_generation(generation, value.clone());
                return Ok(value);
            }
        }
    }
}

fn spawn_chat_pii_redaction_runtime_config_refresh(
    state: AppState,
    cache: ChatPiiRedactionRuntimeConfigCacheHandle,
    guard: ChatPiiRedactionRuntimeConfigLoadGuard,
) {
    tokio::spawn(async move {
        let generation = guard.generation();
        match load_chat_pii_redaction_runtime_config(&state).await {
            Ok(value) => cache.insert_if_generation(generation, value),
            Err(err) => {
                tracing::warn!(
                    error = ?err,
                    "gateway failed to refresh chat pii redaction runtime config"
                );
            }
        }
        drop(guard);
    });
}

async fn load_chat_pii_redaction_runtime_config(
    state: &AppState,
) -> Result<ChatPiiRedactionRuntimeConfig, GatewayError> {
    let enabled = state
        .read_system_config_json_value("module.chat_pii_redaction.enabled")
        .await?
        .as_ref()
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !enabled {
        return Ok(ChatPiiRedactionRuntimeConfig::disabled());
    }
    let rules = state
        .read_system_config_json_value("module.chat_pii_redaction.rules")
        .await?;
    let cache_ttl_seconds = state
        .read_system_config_json_value("module.chat_pii_redaction.cache_ttl_seconds")
        .await?
        .as_ref()
        .and_then(Value::as_u64);
    let placeholder_prefix = state
        .read_system_config_json_value("module.chat_pii_redaction.placeholder_prefix")
        .await?
        .as_ref()
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(compile_chat_pii_redaction_runtime_config(
        rules.as_ref(),
        cache_ttl_seconds,
        placeholder_prefix.as_deref(),
    )?)
}
