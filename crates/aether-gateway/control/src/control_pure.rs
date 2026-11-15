//! Pure control-plane predicates, matchers, and header readers.
//!
//! Everything here used to sit next to the auth gate, the credential extractor,
//! and the route classifiers in `apps/aether-gateway`. Each item is a total
//! function over request metadata: no `async`, no `AppState`, no database, no
//! cache, no environment read, and no logging sink. The callers in the binary
//! are the imperative shell; this module is the functional core they consult.
//!
//! The vocabulary these functions speak (`GatewayControlDecision`,
//! `GatewayControlAuthContext`, `GatewayLocalAuthRejection`, `PublicRequestContext`)
//! already lives in this crate, which is why the predicates belong here too.

use aether_ai_formats::ClientSurface;

use crate::{
    GatewayControlAuthContext, GatewayControlDecision, GatewayLocalAuthRejection,
    PublicRequestContext,
};

// ---------------------------------------------------------------------------
// Header readers
// ---------------------------------------------------------------------------

/// Single header value, trimmed, dropping empty values.
///
/// Mirrors the binary's `crate::headers::header_value_str`, which lives above
/// this crate and therefore cannot be named from here.
fn header_value_str(headers: &http::HeaderMap, key: &str) -> Option<String> {
    headers
        .get(key)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

/// Mirrors the binary's `crate::headers::is_json_request`.
fn is_json_request(headers: &http::HeaderMap) -> bool {
    header_value_str(headers, http::header::CONTENT_TYPE.as_str())
        .map(|value| value.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
}

/// A header that appears exactly once, trimmed and non-empty.
///
/// Duplicate values are treated as absent: callers use this for credentials,
/// where two candidate secrets are ambiguous rather than additive.
pub fn unique_header_value_str(headers: &http::HeaderMap, key: &str) -> Option<String> {
    let mut values = headers.get_all(key).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

/// The token half of a `Bearer <token>` authorization value.
pub fn extract_bearer_token(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    let (scheme, token) = trimmed.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        None
    } else {
        Some(token)
    }
}

/// The `key` query parameter, when it carries a non-blank value.
pub fn extract_query_api_key(uri: &http::Uri) -> Option<String> {
    let query = uri.query()?;
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, value)| key == "key" && !value.trim().is_empty())
        .map(|(_, value)| value.into_owned())
}

/// The admin-console client device id, from the header or the query string.
///
/// The shape check is deliberately strict: the value is compared against a
/// stored session device binding, so anything that is not a short opaque token
/// is refused rather than normalized.
pub fn extract_local_admin_client_device_id(
    headers: &http::HeaderMap,
    uri: &http::Uri,
) -> Option<String> {
    let header_value = header_value_str(headers, "x-client-device-id");
    let query_value = uri.query().and_then(|query| {
        url::form_urlencoded::parse(query.as_bytes())
            .find(|(key, _)| key == "client_device_id")
            .map(|(_, value)| value.into_owned())
    });
    let candidate = header_value.or(query_value)?;
    let candidate = candidate.trim();
    if candidate.is_empty()
        || candidate.len() > 128
        || !candidate
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return None;
    }
    Some(candidate.to_string())
}

/// The stored-session user agent, bounded to the length the session table keeps.
pub fn local_admin_user_agent(headers: &http::HeaderMap) -> Option<String> {
    header_value_str(headers, http::header::USER_AGENT.as_str())
        .map(|value| value.chars().take(1000).collect())
}

/// Which credential channel a Claude API request actually used.
pub fn claude_request_auth_channel(headers: &http::HeaderMap) -> &'static str {
    if header_value_str(headers, "x-api-key").is_some()
        || header_value_str(headers, "api-key").is_some()
    {
        "api_key"
    } else if header_value_str(headers, http::header::AUTHORIZATION.as_str())
        .is_some_and(|value| value.trim().to_ascii_lowercase().starts_with("bearer "))
    {
        "bearer_like"
    } else {
        "api_key"
    }
}

/// A genuine WebSocket upgrade (both `Connection: upgrade` and `Upgrade: websocket`).
pub fn is_websocket_upgrade_request(headers: &http::HeaderMap) -> bool {
    let has_upgrade_connection = headers
        .get(http::header::CONNECTION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .map(str::trim)
                .any(|value| value.eq_ignore_ascii_case("upgrade"))
        });
    let has_websocket_upgrade = headers
        .get(http::header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));

    has_upgrade_connection && has_websocket_upgrade
}

// ---------------------------------------------------------------------------
// Hashing and string matching
// ---------------------------------------------------------------------------

/// Lowercase hex SHA-256, the form API keys are stored and compared in.
pub fn hash_api_key(value: &str) -> String {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

/// Case-insensitive, whitespace-tolerant membership test.
pub fn contains_string(items: &[String], target: &str) -> bool {
    items
        .iter()
        .any(|item| item.trim().eq_ignore_ascii_case(target.trim()))
}

/// Push a normalized api format once, preserving first-seen order.
pub fn push_unique_api_format(api_formats: &mut Vec<String>, api_format: &str) {
    let api_format = normalize_api_format_alias(api_format);
    if api_format.is_empty() || api_formats.iter().any(|value| value == &api_format) {
        return;
    }
    api_formats.push(api_format);
}

// ---------------------------------------------------------------------------
// Api-format and auth-decision predicates
// ---------------------------------------------------------------------------

/// Canonical api format spelling, shared with the AI serving layer.
pub fn normalize_api_format_alias(value: &str) -> String {
    aether_ai_formats::normalize_api_format_alias(value)
}

/// The api format the auth gate evaluates for an endpoint signature.
///
/// Antigravity's private `v1internal` surface is authorized as the Gemini
/// generate-content surface, because that is the permission it exercises.
pub fn auth_gate_api_format(auth_endpoint_signature: &str) -> String {
    let normalized = normalize_api_format_alias(auth_endpoint_signature);
    match normalized.as_str() {
        "antigravity:v1internal" => "gemini:generate_content".to_string(),
        _ => normalized,
    }
}

/// Endpoints whose narrow purpose is stating an identity, not serving traffic.
pub fn auth_gate_identity_only(auth_endpoint_signature: &str) -> bool {
    matches!(
        auth_endpoint_signature.trim().to_ascii_lowercase().as_str(),
        "aether:ccswitch_usage"
    )
}

/// Whether an allowlisted api format admits the requested one.
pub fn api_format_matches(left: &str, right: &str) -> bool {
    aether_scheduler_core::api_format_matches_allowed_value(left, right)
}

/// Whether any allowlist entry admits the requested api format or an alias of it.
pub fn contains_api_format_or_alias(items: &[String], target: &str) -> bool {
    items.iter().any(|item| api_format_matches(item, target))
}

/// Whether an allowlist entry names the requested provider, by id, name, or type.
pub fn allowed_provider_value_matches_requested_provider(
    allowed_value: &str,
    requested_provider: &str,
) -> bool {
    aether_scheduler_core::provider_matches_allowed_value(
        allowed_value,
        requested_provider,
        requested_provider,
        requested_provider,
    )
}

/// API keys expire at whole seconds, inclusive of the expiry second.
pub fn api_key_is_expired(expires_at_unix_secs: Option<u64>, now_unix_secs: u64) -> bool {
    expires_at_unix_secs.is_some_and(|expires_at| expires_at <= now_unix_secs)
}

/// Route kinds that stay routable even when no data-backed auth context resolves.
pub fn allows_missing_data_backed_auth_context(decision: &GatewayControlDecision) -> bool {
    matches!(
        decision.route_kind.as_deref(),
        Some("chat" | "cli" | "compact")
    )
}

/// Turn a refreshed auth context into an explicit invalid-key rejection.
pub fn deny_refreshed_auth_context(
    mut auth_context: GatewayControlAuthContext,
) -> GatewayControlAuthContext {
    auth_context.access_allowed = false;
    auth_context.local_rejection = Some(GatewayLocalAuthRejection::InvalidApiKey);
    auth_context.balance_remaining = None;
    auth_context
}

/// The local rejection the proxy may trust without re-authenticating.
pub fn trusted_auth_local_rejection(
    decision: Option<&GatewayControlDecision>,
    _headers: &http::HeaderMap,
) -> Option<GatewayLocalAuthRejection> {
    let decision = decision?;
    if decision.route_class.as_deref() != Some("ai_public") {
        return None;
    }

    decision
        .local_auth_rejection
        .clone()
        .or_else(|| decision.auth_context.as_ref()?.local_rejection.clone())
}

/// Whether the body must be buffered before local auth can run.
pub fn should_buffer_request_for_local_auth(
    decision: Option<&GatewayControlDecision>,
    headers: &http::HeaderMap,
) -> bool {
    let Some(decision) = decision else {
        return false;
    };
    decision.route_class.as_deref() == Some("ai_public")
        && decision.route_kind.as_deref() != Some("files")
        && is_json_request(headers)
}

// ---------------------------------------------------------------------------
// Path and route classification predicates
// ---------------------------------------------------------------------------

/// Client surface inferred from Claude-compatible request headers.
pub fn detect_claude_client_surface(headers: &http::HeaderMap) -> ClientSurface {
    let user_agent = header_value_str(headers, http::header::USER_AGENT.as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let x_app_is_cli = header_value_str(headers, "x-app")
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("cli"));
    if user_agent.contains("claude-code")
        || user_agent.contains("claude-cli")
        || user_agent.contains("claude code")
        || x_app_is_cli
        || header_value_str(headers, "x-claude-code-session-id").is_some()
    {
        ClientSurface::ClaudeCode
    } else if user_agent.contains("anthropic/")
        || header_value_str(headers, "x-stainless-lang").is_some()
    {
        ClientSurface::AnthropicSdk
    } else {
        ClientSurface::GenericCompatible
    }
}

/// The auth signature of the shared `/v1/models` surface, from credentials alone.
pub fn detect_public_models_auth_signature(uri: &http::Uri, headers: &http::HeaderMap) -> String {
    let has_claude_key = header_value_str(headers, "x-api-key")
        .or_else(|| header_value_str(headers, "api-key"))
        .is_some();
    let has_anthropic_version = header_value_str(headers, "anthropic-version").is_some();
    if has_claude_key && has_anthropic_version {
        return "claude:messages".to_string();
    }

    let has_gemini_key = header_value_str(headers, "x-goog-api-key").is_some()
        || uri.query().is_some_and(|query| {
            url::form_urlencoded::parse(query.as_bytes())
                .any(|(key, value)| key == "key" && !value.trim().is_empty())
        });
    if has_gemini_key {
        return "gemini:generate_content".to_string();
    }

    let has_codex_client_version = uri.path() == "/v1/models"
        && uri.query().is_some_and(|query| {
            url::form_urlencoded::parse(query.as_bytes()).any(|(key, _)| key == "client_version")
        });
    if has_codex_client_version {
        return "openai:responses".to_string();
    }

    if uri.path().starts_with("/v1beta/models") {
        return "gemini:generate_content".to_string();
    }

    "openai:chat".to_string()
}

/// Gemini `:generateContent`-family model routes.
pub fn is_gemini_models_route(path: &str) -> bool {
    (path.starts_with("/v1/models/") || path.starts_with("/v1beta/models/"))
        && (path.contains(":generateContent")
            || path.contains(":streamGenerateContent")
            || path.contains(":embedContent")
            || path.contains(":batchEmbedContents"))
}

/// Gemini long-running-operation routes.
pub fn is_gemini_operation_route(path: &str) -> bool {
    (path.starts_with("/v1beta/models/") && path.contains("/operations/"))
        || path == "/v1beta/operations"
        || path.starts_with("/v1beta/operations/")
}

/// Gemini file upload and per-file routes.
pub fn is_gemini_files_method(method: &http::Method, normalized_path: &str) -> bool {
    (method == http::Method::POST && normalized_path == "/upload/v1beta/files")
        || ((method == http::Method::GET || method == http::Method::DELETE)
            && normalized_path.starts_with("/v1beta/files"))
}

/// Codex's standalone realtime WebSocket is distinguished from the ordinary
/// OpenAI Realtime API by its `intent=quicksilver` selector.  Keep this check
/// deliberately narrow: `call_id` is also used by ordinary OpenAI Realtime
/// sideband sockets, and neither it nor a model query may select the
/// `codex:live` permission surface on its own.
pub fn realtime_query_has_codex_live_intent(query: Option<&str>) -> bool {
    let mut seen = false;
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        if key.eq_ignore_ascii_case("intent") {
            if seen || !value.eq_ignore_ascii_case("quicksilver") {
                return false;
            }
            seen = true;
        }
    }
    seen
}

/// Codex realtime v2 intentionally omits the v1 `intent=quicksilver` query
/// marker.  Its default headers still carry the stable Codex originator, so
/// use that identity plus a model query to select the Codex Live permission
/// surface without stealing ordinary OpenAI Realtime sockets.
pub fn realtime_query_is_codex_v2(query: Option<&str>, headers: &http::HeaderMap) -> bool {
    let mut has_model = false;
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        // V2 has no intent marker. If one is present, let the normal
        // Realtime/V1 classifier handle it instead of silently treating a
        // conflicting request as Codex V2.
        if key.eq_ignore_ascii_case("intent") || key.eq_ignore_ascii_case("call_id") {
            return false;
        }
        if key.eq_ignore_ascii_case("model") && !value.trim().is_empty() {
            has_model = true;
        }
    }
    if !has_model {
        return false;
    }
    let Some(originator) = header_value_str(headers, "originator") else {
        return false;
    };
    originator.split_whitespace().next().is_some_and(|value| {
        value.eq_ignore_ascii_case("codex_cli_rs")
            || value.to_ascii_lowercase().starts_with("codex_cli_rs/")
            || value.eq_ignore_ascii_case("codex_work_desktop")
            || value.eq_ignore_ascii_case("codex_work_web")
            || value.eq_ignore_ascii_case("codex_work_mobile")
    })
}

/// `prefix` followed by exactly one non-empty path segment.
///
/// This variant does not tolerate a trailing slash on the whole path; callers
/// that hand it a trimmed path use this one.
pub fn has_single_segment_after_prefix(path: &str, prefix: &str) -> bool {
    let Some(suffix) = path.strip_prefix(prefix) else {
        return false;
    };
    !suffix.is_empty() && !suffix.contains('/')
}

/// `prefix` followed by exactly one non-empty path segment, ignoring a trailing
/// slash on the whole path.
pub fn has_single_segment_after_prefix_trimmed(path: &str, prefix: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    let Some(segment) = trimmed.strip_prefix(prefix) else {
        return false;
    };
    !segment.is_empty() && !segment.contains('/')
}

/// `prefix` + one segment + `suffix`, ignoring a trailing slash on the whole path.
pub fn has_single_nested_suffix_after_prefix(path: &str, prefix: &str, suffix: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    let Some(rest) = trimmed.strip_prefix(prefix) else {
        return false;
    };
    let Some((segment, actual_suffix)) = rest.split_once('/') else {
        return false;
    };
    !segment.is_empty() && !segment.contains('/') && actual_suffix == suffix
}

/// Admin overview route kinds, keyed by the path below `/api/admin/overview/`.
pub fn classify_overview_route(method: &http::Method, path: &str) -> Option<&'static str> {
    if method != http::Method::GET {
        return None;
    }
    match path.strip_prefix("/api/admin/overview/")? {
        "dashboard" => Some("dashboard"),
        "dashboard/summary" => Some("dashboard_summary"),
        "dashboard/total" => Some("dashboard_total"),
        "dashboard/charts" => Some("dashboard_charts"),
        "summary" => Some("summary"),
        "timeseries" => Some("timeseries"),
        "breakdown" => Some("breakdown"),
        "users" => Some("users"),
        "consumption" => Some("consumption"),
        "costs" => Some("costs"),
        "operations/live" => Some("operations_live"),
        "operations/performance" => Some("operations_performance"),
        "operations/resources" => Some("operations_resources"),
        detail
            if detail
                .strip_prefix("users/")
                .is_some_and(|id| !id.is_empty() && !id.contains('/')) =>
        {
            Some("user_detail")
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Public-surface predicates
// ---------------------------------------------------------------------------

/// Whether a public AI route must be buffered before local handling.
///
/// These families either need the whole body to authorize (`count_tokens`,
/// embedding, rerank) or rewrite it in place (Antigravity), so the body cannot
/// be streamed straight through.
pub fn ai_public_local_requires_buffered_body(
    request_context: &PublicRequestContext<GatewayControlDecision>,
) -> bool {
    request_context
        .control_decision
        .as_ref()
        .is_some_and(|decision| {
            decision.route_class.as_deref() == Some("ai_public")
                && request_context.request_method == http::Method::POST
                && ((decision.route_family.as_deref() == Some("claude")
                    && decision.route_kind.as_deref() == Some("count_tokens"))
                    || (decision.route_family.as_deref() == Some("openai")
                        && decision.route_kind.as_deref() == Some("embedding")
                        && request_context.request_path == "/v1/embeddings")
                    || (decision.route_family.as_deref() == Some("openai")
                        && decision.route_kind.as_deref() == Some("rerank")
                        && request_context.request_path == "/v1/rerank")
                    || (decision.route_family.as_deref() == Some("antigravity")
                        && decision.route_kind.as_deref() != Some("stream_generate_content")))
        })
}
