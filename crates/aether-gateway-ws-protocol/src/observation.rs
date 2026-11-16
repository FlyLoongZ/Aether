//! Structured terminal observation for the Responses lane.
//!
//! Turns the stream terminal summary a run produces into the shape the usage
//! report and the client frame both need, and decides which provider events
//! deserve a structured frame.

//! Responses WebSocket 的终态观测入口。
//!
//! 这条传输收到的本来就是结构化的 Responses 协议事件。观测路径曾把每个事件序列化
//! 成 `data: {json}\n\n` 供面向 SSE 的 `push_line` 使用，再解码回 `Value`，多出一次
//! 往返，且拼装的伪 SSE 形状一旦遇到转义或分块变化就会与真实事件分叉。现在观测走
//! [`StreamingStandardTerminalObserver::push_event`]，直接消费
//! `frame.protocol_events()` 借出的事件。
//!
//! body capture 不走这条路，仍保持 `data: {json}\n\n`：`aether_usage_runtime::report`
//! 用 `line.strip_prefix("data:")` 解析捕获内容来判定 `StreamCapturedTerminalState`
//! （`stream_report_represents_failure` 的一个 OR 项），换成结构化 JSON 会让终态判定
//! 恒为 Missing。见 [`super::turn::ResponsesProviderAttempt::capture_client_frame`]。

use serde_json::Value;

use aether_ai_formats::api::StreamingStandardTerminalObserver;
use aether_contracts::ExecutionStreamTerminalSummary;

/// 包一层 [`StreamingStandardTerminalObserver`]，只暴露结构化入口。
/// 这里没有任何接受字节的方法，观测路径无法改回 `push_line`。
#[derive(Default)]
pub struct ResponsesStructuredTerminalObserver {
    inner: StreamingStandardTerminalObserver,
}

impl ResponsesStructuredTerminalObserver {
    /// 观测一帧里的全部协议事件。
    ///
    /// 第一个被拒绝的事件就停止推进并把摘要标成 parser_error：解析器的状态机是
    /// 有顺序的，跳过一个事件继续喂后面的只会得到更没意义的摘要。
    pub fn observe_events(&mut self, report_context: &Value, events: &[&Value]) {
        for event in events
            .iter()
            .copied()
            .filter(|event| event_is_relevant_to_terminal_observation(event))
        {
            if let Err(error) = self.inner.push_event(report_context, event) {
                self.inner.disable_with_error(error.to_string());
                break;
            }
        }
    }

    pub fn disable_with_error(&mut self, parser_error: impl Into<String>) {
        self.inner.disable_with_error(parser_error);
    }

    pub fn finish(&mut self, report_context: &Value) -> ExecutionStreamTerminalSummary {
        match self.inner.finish(report_context) {
            Ok(Some(summary)) => summary,
            Ok(None) => ExecutionStreamTerminalSummary::default(),
            Err(error) => {
                self.inner.disable_with_error(error.to_string());
                self.inner.latest_summary().cloned().unwrap_or_default()
            }
        }
    }
}

/// The WebSocket relay is not a Responses schema gateway: it forwards events
/// opaquely, and this observer consumes only the identity and terminal snapshots
/// usage and settlement need. A future `response.*` delta must not fail
/// observation merely because the canonical streaming parser does not know it.
fn event_is_relevant_to_terminal_observation(event: &Value) -> bool {
    matches!(
        event.get("type").and_then(Value::as_str),
        Some(
            "response.created"
                | "response.in_progress"
                | "response.queued"
                | "response.completed"
                | "response.done"
                | "response.failed"
                | "response.incomplete"
                | "response.cancelled"
                | "error"
        )
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ResponsesStructuredTerminalObserver;

    fn report_context() -> serde_json::Value {
        json!({
            "provider_api_format": "openai:responses",
            "client_api_format": "openai:responses",
        })
    }

    #[test]
    fn structured_events_reach_the_terminal_summary_without_sse_text() {
        let context = report_context();
        let created = json!({"type": "response.created", "response": {"id": "resp_ws", "model": "gpt-5-codex"}});
        let completed = json!({
            "type": "response.completed",
            "response": {
                "id": "resp_ws",
                "model": "gpt-5-codex",
                "status": "completed",
                "usage": {"input_tokens": 9, "output_tokens": 4, "total_tokens": 13},
            },
        });

        let mut observer = ResponsesStructuredTerminalObserver::default();
        observer.observe_events(&context, &[&created, &completed]);
        let summary = observer.finish(&context);

        assert!(summary.observed_finish);
        assert_eq!(summary.response_id.as_deref(), Some("resp_ws"));
        let usage = summary
            .standardized_usage
            .as_ref()
            .expect("a completed response carries usage");
        assert_eq!(usage.input_tokens, 9);
        assert_eq!(usage.output_tokens, 4);
        assert!(summary.parser_error.is_none());
    }

    /// 批量帧里的多个事件按顺序喂入，usage 不能因为批量而丢失。
    #[test]
    fn a_batched_frame_keeps_the_usage_of_its_last_event() {
        let context = report_context();
        let events = [
            json!({"type": "response.created", "response": {"id": "resp_ws", "model": "m"}}),
            json!({
                "type": "response.output_text.delta",
                "item_id": "msg",
                "output_index": 0,
                "content_index": 0,
                "delta": "hi",
            }),
            json!({
                "type": "response.completed",
                "response": {
                    "id": "resp_ws",
                    "model": "m",
                    "status": "completed",
                    "usage": {"input_tokens": 3, "output_tokens": 1, "total_tokens": 4},
                },
            }),
        ];
        let borrowed: Vec<&serde_json::Value> = events.iter().collect();

        let mut observer = ResponsesStructuredTerminalObserver::default();
        observer.observe_events(&context, &borrowed);
        let summary = observer.finish(&context);

        let usage = summary
            .standardized_usage
            .as_ref()
            .expect("usage survives batching");
        assert_eq!(usage.input_tokens, 3);
        assert_eq!(usage.output_tokens, 1);
        assert_eq!(usage.dimensions.get("total_tokens"), Some(&json!(4)));
    }

    #[test]
    fn future_and_provider_private_events_are_ignored_only_by_the_side_observer() {
        let context = report_context();
        let private = json!({
            "type": "codex.response.metadata",
            "private_future_field": {"shape": "unknown"},
        });
        let future = json!({
            "type": "response.future_capability.delta",
            "future_capability": {"nested": [1, 2, 3]},
        });
        let completed = json!({
            "type": "response.completed",
            "response": {
                "id": "resp_future",
                "model": "future-model",
                "status": "completed",
                "future_response_field": {"also": "unknown"},
                "usage": {"input_tokens": 5, "output_tokens": 2, "total_tokens": 7},
            },
        });

        let mut observer = ResponsesStructuredTerminalObserver::default();
        observer.observe_events(&context, &[&private, &future, &completed]);
        let summary = observer.finish(&context);

        assert!(summary.observed_finish);
        assert_eq!(summary.response_id.as_deref(), Some("resp_future"));
        assert_eq!(summary.unknown_event_count, 0);
        assert_eq!(
            summary
                .standardized_usage
                .as_ref()
                .map(|usage| (usage.input_tokens, usage.output_tokens)),
            Some((5, 2))
        );
        assert!(summary.parser_error.is_none());
    }

    #[test]
    fn a_disabled_observer_reports_the_parser_error() {
        let context = report_context();
        let mut observer = ResponsesStructuredTerminalObserver::default();
        observer.disable_with_error("upstream event was not valid JSON");
        let summary = observer.finish(&context);
        assert_eq!(
            summary.parser_error.as_deref(),
            Some("upstream event was not valid JSON")
        );
    }
}
