//! 「响应体是否带有用户可见输出」的判定。
//!
//! 上游回 2xx 却没有任何可见内容时，同步请求要按失败处理。代理路径与模型测试问的是同一个
//! 问题，判定必须只有一处实现，否则同一响应会在两条路径上得出不同结论。
//!
//! 三种响应形状（Gemini generateContent、OpenAI chat、OpenAI responses）互不混用，逐条判定、
//! 任一命中即为真；空 `choices`、以 `length` 收尾都算没有输出。

use serde_json::Value;

/// 响应体是否携带用户可见输出。
pub fn response_body_has_visible_output(body: &Value) -> bool {
    gemini_generate_content_body_has_visible_output(body)
        || openai_chat_response_has_visible_output(body)
        || openai_responses_body_has_visible_output(body)
}

/// 只看 Gemini generateContent 那一半：调用方已按 `gemini:generate_content` 限定过响应形状。
pub fn gemini_generate_content_body_has_visible_output(value: &Value) -> bool {
    crate::formats::gemini::generate_content::response::from_raw(value).is_some()
}

fn openai_chat_response_has_visible_output(body: &Value) -> bool {
    body.get("choices")
        .and_then(Value::as_array)
        .is_some_and(|choices| {
            choices.iter().any(|choice| {
                choice
                    .get("message")
                    .or_else(|| choice.get("delta"))
                    .is_some_and(message_like_value_has_visible_output)
                    || value_has_non_empty_text(choice.get("text"))
                    || choice
                        .get("finish_reason")
                        .and_then(Value::as_str)
                        .is_some_and(|value| !value.trim().is_empty() && value != "length")
            })
        })
}

fn openai_responses_body_has_visible_output(body: &Value) -> bool {
    body.get("output")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| matches!(kind, "function_call" | "image_generation_call"))
                    || item
                        .get("content")
                        .and_then(Value::as_array)
                        .is_some_and(|content| {
                            content.iter().any(response_content_has_visible_output)
                        })
            })
        })
}

fn message_like_value_has_visible_output(value: &Value) -> bool {
    value_has_non_empty_text(value.get("content"))
        || value
            .get("tool_calls")
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
}

fn response_content_has_visible_output(value: &Value) -> bool {
    value_has_non_empty_text(value.get("text"))
        || value
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| matches!(kind, "function_call" | "output_image"))
}

fn value_has_non_empty_text(value: Option<&Value>) -> bool {
    match value {
        Some(Value::String(text)) => !text.trim().is_empty(),
        Some(Value::Array(items)) => items.iter().any(|item| {
            value_has_non_empty_text(item.get("text"))
                || value_has_non_empty_text(item.get("content"))
                || item
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| matches!(kind, "image_url" | "input_image"))
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn openai_chat_bodies_report_visible_text_only_when_they_have_some() {
        assert!(response_body_has_visible_output(&json!({
            "choices": [{ "message": { "role": "assistant", "content": "hi" } }]
        })));
        assert!(response_body_has_visible_output(&json!({
            "choices": [{ "delta": { "content": "hi" } }]
        })));
        assert!(response_body_has_visible_output(&json!({
            "choices": [{ "message": { "content": "", "tool_calls": [{ "id": "call_1" }] } }]
        })));
        assert!(response_body_has_visible_output(&json!({
            "choices": [{ "message": { "content": "" }, "finish_reason": "stop" }]
        })));
        assert!(!response_body_has_visible_output(&json!({ "choices": [] })));
        assert!(!response_body_has_visible_output(&json!({
            "choices": [{ "delta": { "content": "" }, "finish_reason": "length" }]
        })));
        assert!(!response_body_has_visible_output(
            &json!({ "id": "chatcmpl_1" })
        ));
    }

    #[test]
    fn openai_responses_bodies_report_visible_output_only_when_they_have_some() {
        assert!(response_body_has_visible_output(&json!({
            "output": [{ "type": "message", "content": [{ "type": "output_text", "text": "hi" }] }]
        })));
        assert!(response_body_has_visible_output(&json!({
            "output": [{ "type": "function_call", "name": "lookup" }]
        })));
        assert!(!response_body_has_visible_output(&json!({ "output": [] })));
        assert!(!response_body_has_visible_output(&json!({
            "output": [{ "type": "message", "content": [{ "type": "output_text", "text": "  " }] }]
        })));
    }

    #[test]
    fn empty_capture_envelopes_are_not_visible_output() {
        assert!(!response_body_has_visible_output(&json!({ "chunks": [] })));
        assert!(!response_body_has_visible_output(&json!({})));
        assert!(!response_body_has_visible_output(&json!(null)));
    }

    #[test]
    fn gemini_half_is_reachable_on_its_own() {
        let gemini_body = json!({
            "candidates": [{
                "content": { "role": "model", "parts": [{ "text": "hi" }] },
                "finishReason": "STOP"
            }]
        });
        assert!(gemini_generate_content_body_has_visible_output(
            &gemini_body
        ));
        assert!(response_body_has_visible_output(&gemini_body));
        assert!(!gemini_generate_content_body_has_visible_output(&json!({})));
    }
}
