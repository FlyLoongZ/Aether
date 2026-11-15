use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use http::{request::Parts, HeaderMap};
use serde_json::Value;
use uuid::Uuid;

use aether_ai_formats::{codex_turn_metadata_signals, parse_codex_turn_metadata};

use crate::ai_serving::transport::ProviderOutboundRequestContext;
use crate::client_session_affinity::{
    codex_session_id_from_request, value_at_map_path, value_at_path,
};
use crate::headers::header_value_str;

#[derive(Debug, Clone)]
pub(crate) struct CodexFingerprintContextSlot(Arc<OnceLock<ProviderOutboundRequestContext>>);

impl Default for CodexFingerprintContextSlot {
    fn default() -> Self {
        Self(Arc::new(OnceLock::new()))
    }
}

impl CodexFingerprintContextSlot {
    fn resolve(&self, headers: &HeaderMap, body_json: &Value) -> ProviderOutboundRequestContext {
        self.0
            .get_or_init(|| {
                build_codex_fingerprint_context(headers, body_json, Uuid::now_v7().to_string())
            })
            .clone()
    }
}

pub(crate) fn resolve_codex_fingerprint_context(
    parts: &Parts,
    body_json: &Value,
) -> ProviderOutboundRequestContext {
    if let Some(context) = parts
        .extensions
        .get::<ProviderOutboundRequestContext>()
        .cloned()
    {
        return context;
    }
    if let Some(slot) = parts.extensions.get::<CodexFingerprintContextSlot>() {
        return slot.resolve(&parts.headers, body_json);
    }
    build_codex_fingerprint_context(&parts.headers, body_json, Uuid::now_v7().to_string())
}

pub(crate) fn install_codex_fingerprint_context_slot(parts: &mut Parts) {
    if parts
        .extensions
        .get::<ProviderOutboundRequestContext>()
        .is_none()
        && parts
            .extensions
            .get::<CodexFingerprintContextSlot>()
            .is_none()
    {
        parts
            .extensions
            .insert(CodexFingerprintContextSlot::default());
    }
}

#[cfg(test)]
pub(crate) fn ensure_codex_fingerprint_context(
    parts: &mut Parts,
    body_json: &Value,
) -> ProviderOutboundRequestContext {
    let context = resolve_codex_fingerprint_context(parts, body_json);
    if parts
        .extensions
        .get::<ProviderOutboundRequestContext>()
        .is_none()
    {
        parts.extensions.remove::<CodexFingerprintContextSlot>();
        parts.extensions.insert(context.clone());
    }
    context
}

pub(crate) fn attach_codex_logical_turn_context(
    parts: &mut Parts,
    body_json: &Value,
    logical_turn_id: &str,
) -> ProviderOutboundRequestContext {
    let context =
        build_codex_fingerprint_context(&parts.headers, body_json, logical_turn_id.to_string());
    parts.extensions.remove::<CodexFingerprintContextSlot>();
    parts.extensions.insert(context.clone());
    context
}

pub(crate) fn restore_codex_logical_turn_context(
    parts: &mut Parts,
    context: &ProviderOutboundRequestContext,
) {
    parts.extensions.remove::<CodexFingerprintContextSlot>();
    parts.extensions.insert(context.clone());
}

fn build_codex_fingerprint_context(
    headers: &HeaderMap,
    body_json: &Value,
    logical_turn_id: String,
) -> ProviderOutboundRequestContext {
    let signals = codex_request_signals_from_request(headers, Some(body_json));
    let mut context = ProviderOutboundRequestContext::new(logical_turn_id, current_unix_millis());

    if let Some(turn_id) = signals.turn_id {
        context = context.with_original_turn_id(turn_id);
    }
    if let Some(session_id) = signals.thread_id.or(signals.session_id) {
        context = context.with_original_client_session_id(session_id);
    }
    if let Some(prompt_cache_key) = signals.prompt_cache_key {
        context = context.with_original_prompt_cache_key(prompt_cache_key);
    }

    context
}

fn current_unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use http::{HeaderMap, HeaderName, HeaderValue};
    use serde_json::json;

    use super::*;

    fn request_headers(values: &[(&str, &str)]) -> HeaderMap {
        values
            .iter()
            .map(|(name, value)| {
                (
                    HeaderName::from_bytes(name.as_bytes()).expect("valid test header name"),
                    HeaderValue::from_bytes(value.as_bytes()).expect("valid test header value"),
                )
            })
            .collect()
    }

    #[test]
    fn request_signals_are_captured_once_for_the_logical_turn() {
        let request = http::Request::builder()
            .header("thread-id", "header-thread")
            .body(())
            .expect("request should build");
        let (mut parts, _) = request.into_parts();
        let body = json!({
            "prompt_cache_key": "client-cache",
            "client_metadata": {
                "turn_id": "client-turn",
                "thread_id": "body-thread"
            }
        });

        let context = attach_codex_logical_turn_context(&mut parts, &body, "logical-turn");

        assert_eq!(context.logical_turn_id(), "logical-turn");
        assert_eq!(context.original_turn_id(), Some("client-turn"));
        assert_eq!(context.original_client_session_id(), Some("header-thread"));
        assert_eq!(context.original_prompt_cache_key(), Some("client-cache"));
        assert_eq!(
            parts.extensions.get::<ProviderOutboundRequestContext>(),
            Some(&context)
        );
    }

    #[test]
    fn restored_context_wins_over_retry_request_signals() {
        let original = ProviderOutboundRequestContext::new("logical-turn", 1234)
            .with_original_turn_id("original-turn")
            .with_original_client_session_id("original-thread")
            .with_original_prompt_cache_key("original-cache");
        let request = http::Request::builder()
            .body(())
            .expect("request should build");
        let (mut parts, _) = request.into_parts();
        parts
            .headers
            .insert("thread-id", HeaderValue::from_static("retry-thread"));
        restore_codex_logical_turn_context(&mut parts, &original);

        let resolved = resolve_codex_fingerprint_context(
            &parts,
            &json!({
                "prompt_cache_key": "retry-cache",
                "client_metadata": {"turn_id": "retry-turn"}
            }),
        );

        assert_eq!(resolved, original);
        assert_eq!(resolved.turn_started_at_unix_ms(), 1234);
    }

    #[test]
    fn generated_context_is_persisted_for_http_replanning() {
        let request = http::Request::builder()
            .header("session-id", "client-session")
            .body(())
            .expect("request should build");
        let (mut parts, _) = request.into_parts();
        let body = json!({
            "prompt_cache_key": "client-cache",
            "client_metadata": {"turn_id": "client-turn"}
        });

        let first = ensure_codex_fingerprint_context(&mut parts, &body);
        let second = resolve_codex_fingerprint_context(
            &parts,
            &json!({
                "prompt_cache_key": "retry-cache",
                "client_metadata": {"turn_id": "retry-turn"}
            }),
        );

        assert_eq!(second, first);
        assert_eq!(second.original_turn_id(), Some("client-turn"));
        assert_eq!(second.original_prompt_cache_key(), Some("client-cache"));
    }

    #[test]
    fn installed_slot_reuses_context_across_cloned_parts() {
        let request = http::Request::builder()
            .body(())
            .expect("request should build");
        let (mut parts, _) = request.into_parts();
        install_codex_fingerprint_context_slot(&mut parts);
        let cloned_parts = parts.clone();

        let first = resolve_codex_fingerprint_context(
            &parts,
            &json!({
                "prompt_cache_key": "first-cache",
                "client_metadata": {"turn_id": "first-turn"}
            }),
        );
        let second = resolve_codex_fingerprint_context(
            &cloned_parts,
            &json!({
                "prompt_cache_key": "second-cache",
                "client_metadata": {"turn_id": "second-turn"}
            }),
        );

        assert_eq!(second, first);
        assert_eq!(second.original_turn_id(), Some("first-turn"));
        assert_eq!(second.original_prompt_cache_key(), Some("first-cache"));
    }

    #[test]
    fn request_signals_take_the_session_id_from_the_shared_scope_chain() {
        // The scheduler's scope chain owns session precedence, so the fingerprint
        // must not grow a second list: the explicit Aether header outranks the
        // client's own `session-id`, and an unclaimed thread mirrors the session.
        let headers = request_headers(&[
            ("x-aether-session-id", "aether-session"),
            ("session-id", "header-session"),
        ]);
        let signals = codex_request_signals_from_request(&headers, None);

        assert_eq!(signals.session_id.as_deref(), Some("aether-session"));
        assert_eq!(signals.thread_id.as_deref(), Some("aether-session"));
    }

    #[test]
    fn request_signals_extract_thread_and_prompt_cache_independently() {
        let body = json!({
            "prompt_cache_key": "prompt-cache",
            "client_metadata": {
                "thread_id": "body-thread",
                "x-codex-turn-metadata": {"thread_id": "nested-thread"}
            }
        });
        let headers = request_headers(&[("thread-id", "header-thread")]);
        let header_signals = codex_request_signals_from_request(&headers, Some(&body));
        assert_eq!(header_signals.thread_id.as_deref(), Some("header-thread"));
        assert_eq!(
            header_signals.prompt_cache_key.as_deref(),
            Some("prompt-cache")
        );

        let body_signals = codex_request_signals_from_request(&HeaderMap::new(), Some(&body));
        assert_eq!(body_signals.thread_id.as_deref(), Some("body-thread"));

        let nested_body = json!({
            "client_metadata": {
                "x-codex-turn-metadata": json!({
                    "thread_id": "nested-thread"
                }).to_string()
            }
        });
        let nested_signals =
            codex_request_signals_from_request(&HeaderMap::new(), Some(&nested_body));
        assert_eq!(nested_signals.thread_id.as_deref(), Some("nested-thread"));

        let session_only_body = json!({"client_metadata": {"session_id": "body-session"}});
        let session_only_signals =
            codex_request_signals_from_request(&HeaderMap::new(), Some(&session_only_body));
        assert_eq!(
            session_only_signals.thread_id.as_deref(),
            Some("body-session")
        );
    }

    #[test]
    fn request_signals_use_live_session_header() {
        let headers = request_headers(&[("x-session-id", "live-session")]);
        let signals = codex_request_signals_from_request(&headers, None);

        assert_eq!(signals.session_id.as_deref(), Some("live-session"));
        assert_eq!(signals.thread_id.as_deref(), Some("live-session"));
    }

    #[test]
    fn request_signals_prefer_responses_session_header_over_live_session_header() {
        let headers = request_headers(&[
            ("session-id", "responses-session"),
            ("x-session-id", "live-session"),
        ]);
        let signals = codex_request_signals_from_request(&headers, None);

        assert_eq!(signals.session_id.as_deref(), Some("responses-session"));
        assert_eq!(signals.thread_id.as_deref(), Some("responses-session"));
    }

    #[test]
    fn request_signals_apply_turn_precedence() {
        let headers = request_headers(&[("x-codex-turn-metadata", r#"{"turn_id":"header-turn"}"#)]);
        let direct_body = json!({
            "turn_id": "top-level-turn",
            "client_metadata": {
                "turn_id": "body-turn",
                "x-codex-turn-metadata": {"turn_id": "nested-turn"}
            }
        });
        assert_eq!(
            codex_request_signals_from_request(&headers, Some(&direct_body))
                .turn_id
                .as_deref(),
            Some("body-turn")
        );

        let nested_object_body = json!({
            "turn_id": "top-level-turn",
            "client_metadata": {
                "x-codex-turn-metadata": {"turn_id": "nested-object-turn"}
            }
        });
        assert_eq!(
            codex_request_signals_from_request(&headers, Some(&nested_object_body))
                .turn_id
                .as_deref(),
            Some("nested-object-turn")
        );

        let nested_string_body = json!({
            "turn_id": "top-level-turn",
            "client_metadata": {
                "x-codex-turn-metadata": json!({
                    "turn_id": "nested-string-turn"
                }).to_string()
            }
        });
        assert_eq!(
            codex_request_signals_from_request(&headers, Some(&nested_string_body))
                .turn_id
                .as_deref(),
            Some("nested-string-turn")
        );

        let top_level_body = json!({
            "turn_id": "top-level-turn",
            "client_metadata": {"x-codex-turn-metadata": "not-json"}
        });
        assert_eq!(
            codex_request_signals_from_request(&headers, Some(&top_level_body))
                .turn_id
                .as_deref(),
            Some("top-level-turn")
        );
        assert_eq!(
            codex_request_signals_from_request(&headers, None)
                .turn_id
                .as_deref(),
            Some("header-turn")
        );
    }

    #[test]
    fn request_signals_ignore_client_request_id() {
        let headers = request_headers(&[("x-client-request-id", "request-only-id")]);
        let signals =
            codex_request_signals_from_request(&headers, Some(&json!({"model": "gpt-5"})));

        assert_eq!(signals, CodexRequestSignals::default());
    }
}

// ---------------------------------------------------------------------------
// Codex request signals
// ---------------------------------------------------------------------------
//
// Moved out of `client_session_affinity`: these answer "what did the client call
// this session/thread/turn", which is what the upstream fingerprint needs. The
// scope chain that turns the same headers into a scheduling affinity lives in
// `aether_scheduler_core::client_session_affinity`, and the turn-metadata
// vocabulary both of them decode lives in `aether_ai_formats`.

/// The Codex request identity, as the client spelled it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CodexRequestSignals {
    pub(crate) session_id: Option<String>,
    pub(crate) thread_id: Option<String>,
    pub(crate) turn_id: Option<String>,
    pub(crate) prompt_cache_key: Option<String>,
}

pub(crate) fn codex_request_signals_from_request(
    headers: &HeaderMap,
    body_json: Option<&Value>,
) -> CodexRequestSignals {
    let body_client_metadata = body_json
        .and_then(|body| body.get("client_metadata"))
        .and_then(Value::as_object);
    let body_turn_metadata = codex_turn_metadata_signals(
        body_client_metadata.and_then(|metadata| metadata.get("x-codex-turn-metadata")),
    );
    let header_turn_metadata = header_value_str(headers, "x-codex-turn-metadata")
        .map(|raw| parse_codex_turn_metadata(&raw))
        .unwrap_or_default();

    let native_thread_id = header_value_str(headers, "thread-id")
        .or_else(|| {
            body_client_metadata
                .and_then(|metadata| value_at_map_path(metadata, "thread_id"))
                .map(ToOwned::to_owned)
        })
        .or_else(|| body_turn_metadata.thread_id.clone());
    let turn_id = body_client_metadata
        .and_then(|metadata| value_at_map_path(metadata, "turn_id"))
        .map(ToOwned::to_owned)
        .or_else(|| body_turn_metadata.turn_id.clone())
        .or_else(|| {
            body_json
                .and_then(|body| value_at_path(body, &["turn_id"]))
                .map(ToOwned::to_owned)
        })
        .or(header_turn_metadata.turn_id);
    let prompt_cache_key = body_json
        .and_then(|body| value_at_path(body, &["prompt_cache_key"]))
        .map(ToOwned::to_owned);
    // The native scope chain owns the precedence; asking it for the session id
    // keeps one authority instead of two.
    let session_id = codex_session_id_from_request(headers, body_json)
        .or_else(|| body_turn_metadata.session_id.clone());
    let thread_id = native_thread_id.or_else(|| session_id.clone());

    CodexRequestSignals {
        session_id,
        thread_id,
        turn_id,
        prompt_cache_key,
    }
}
