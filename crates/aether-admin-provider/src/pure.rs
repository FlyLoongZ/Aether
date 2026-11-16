//! Pure helpers this family needs that have no host dependency.
//!
//! ---------------------------------------------------------------------------
//! "Does this provider response carry anything a user would see?"
//! ---------------------------------------------------------------------------
//
// Copied from `apps/aether-gateway/src/ai_serving/api.rs`, which keeps its own
// copy for the proxy path. It is pure — it reads a JSON body and asks
// `aether_ai_formats` whether the body deserializes as a Gemini response — so
// the admin model-test route can answer without borrowing the host.

pub(crate) fn gemini_generate_content_response_has_visible_output(
    body: &serde_json::Value,
) -> bool {
    if aether_ai_formats::formats::gemini::generate_content::response::from_raw(body).is_some() {
        return true;
    }

    openai_chat_response_has_visible_output(body) || openai_responses_body_has_visible_output(body)
}

fn openai_chat_response_has_visible_output(body: &serde_json::Value) -> bool {
    body.get("choices")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|choices| {
            choices.iter().any(|choice| {
                choice
                    .get("message")
                    .or_else(|| choice.get("delta"))
                    .is_some_and(message_like_value_has_visible_output)
                    || value_has_non_empty_text(choice.get("text"))
                    || choice
                        .get("finish_reason")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|value| !value.trim().is_empty() && value != "length")
            })
        })
}

fn openai_responses_body_has_visible_output(body: &serde_json::Value) -> bool {
    body.get("output")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get("type")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|kind| matches!(kind, "function_call" | "image_generation_call"))
                    || item
                        .get("content")
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|content| {
                            content.iter().any(response_content_has_visible_output)
                        })
            })
        })
}

fn message_like_value_has_visible_output(value: &serde_json::Value) -> bool {
    value_has_non_empty_text(value.get("content"))
        || value
            .get("tool_calls")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|items| !items.is_empty())
}

fn response_content_has_visible_output(value: &serde_json::Value) -> bool {
    value_has_non_empty_text(value.get("text"))
        || value
            .get("type")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|kind| matches!(kind, "function_call" | "output_image"))
}

fn value_has_non_empty_text(value: Option<&serde_json::Value>) -> bool {
    match value {
        Some(serde_json::Value::String(text)) => !text.trim().is_empty(),
        Some(serde_json::Value::Array(items)) => items.iter().any(|item| {
            value_has_non_empty_text(item.get("text"))
                || value_has_non_empty_text(item.get("content"))
                || item
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|kind| matches!(kind, "image_url" | "input_image"))
        }),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// "Which pool-score row does this provider key own?"
// ---------------------------------------------------------------------------
//
// Copied verbatim from `apps/aether-gateway/src/ai_serving/planner/pool_scores.rs`,
// which keeps its own copy for the request path (`build_provider_key_pool_score_upsert`).
// Both halves are pure: the scope is three constants, and the id is a formatted
// pair of `aether_ai_formats::planner_pure::stable_hash` calls — the same hash
// the app's copy imports, so the two cannot drift in the one thing that matters.
// They belong next to the upsert that writes the row; until that moves down here,
// both copies carry this note.
//
// A second opinion about the id is what would hurt: `read_admin_pool_scores_by_key_id`
// looks rows up by this string, and an off-by-one-format copy would silently
// return no scores instead of failing.

pub(crate) fn provider_key_pool_score_scope(
) -> aether_data_contracts::repository::pool_scores::PoolScoreScope {
    use aether_data_contracts::repository::pool_scores::{
        PoolScoreScope, POOL_SCORE_CAPABILITY_ACCOUNT, POOL_SCORE_SCOPE_KIND_ACCOUNT,
    };

    PoolScoreScope {
        capability: POOL_SCORE_CAPABILITY_ACCOUNT.to_string(),
        scope_kind: POOL_SCORE_SCOPE_KIND_ACCOUNT.to_string(),
        scope_id: None,
    }
}

pub(crate) fn provider_key_pool_score_id(
    identity: &aether_data_contracts::repository::pool_scores::PoolMemberIdentity,
    scope: &aether_data_contracts::repository::pool_scores::PoolScoreScope,
) -> String {
    let raw = format!(
        "{}:{}:{}:{}:{}:{}:{}",
        identity.pool_kind,
        identity.pool_id,
        identity.member_kind,
        identity.member_id,
        scope.capability,
        scope.scope_kind,
        scope.scope_id.as_deref().unwrap_or("*")
    );
    format!(
        "pms-{:016x}-{:016x}",
        aether_ai_formats::planner_pure::stable_hash(raw.as_bytes()),
        aether_ai_formats::planner_pure::stable_hash(identity.member_id.as_bytes())
    )
}

// ---------------------------------------------------------------------------
// "Is this a base URL an admin endpoint may store?"
// ---------------------------------------------------------------------------
//
// Copied verbatim from `apps/aether-gateway/src/handlers/public/catalog_helpers.rs`,
// which keeps its own copy for the public catalogue and the system importer. It is
// pure — `url::Url` parsing plus six rejections — so the fixed-provider endpoint
// builder can answer without borrowing the host.
//
// The messages are user-facing (`400` details under the `base_url` field), which
// is why the copy must stay character-for-character: the console shows this text
// next to the input it came from, and two spellings of "base_url 不允许包含查询
// 参数或片段" would be two different answers to the same edit.
//
// It belongs in `aether-provider-transport` next to the request-URL builders that
// consume the result; until it moves, both copies carry this note.

/// Normalize an admin-entered base URL into the stored form.
pub(crate) fn normalize_admin_base_url(base_url: &str) -> Result<String, String> {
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

#[cfg(test)]
mod normalize_admin_base_url_tests {
    use super::normalize_admin_base_url;

    #[test]
    fn endpoint_base_url_rejects_embedded_credentials_and_hidden_suffixes() {
        for value in [
            "https://user:password@api.example.test/v1",
            "https://api.example.test/v1?key=secret",
            "https://api.example.test/v1#secret",
            "ftp://api.example.test/v1",
            "api.example.test/v1",
            "",
        ] {
            assert!(normalize_admin_base_url(value).is_err(), "accepted {value}");
        }
    }

    #[test]
    fn endpoint_base_url_trims_and_drops_the_trailing_slash() {
        assert_eq!(
            normalize_admin_base_url("http://127.0.0.1:18181/v1/").expect("valid base URL"),
            "http://127.0.0.1:18181/v1"
        );
    }
}
