//! Client-visible SSE terminal detection.
//!
//! A proxied stream is "complete" from the client's point of view when the last
//! event it can see is terminal, which is not the same as the upstream having
//! closed. The tracker answers that from bytes as they leave the gateway, so it is
//! protocol knowledge, not gateway knowledge. `stream_pump` and the direct
//! passthrough finalizer both need it.
//!
//! A client-visible record over the detector ceiling is dropped, not buffered, since
//! the only question is whether a terminal event arrived: dropping cannot make a
//! record terminal, so the tracker reports "not complete" instead of buffering a
//! malformed stream without bound.

use serde_json::Value;

pub const SSE_TERMINAL_DETECTOR_MAX_RECORD_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SseTerminalPolicy {
    AnyKnown,
    AnthropicMessageStop,
}

#[derive(Default)]
pub struct ClientVisibleStreamCompletionTracker {
    line_buffer: Vec<u8>,
    event_type: Option<String>,
    data_payload: String,
    has_data_payload: bool,
    record_bytes: usize,
    dropping_oversized_record: bool,
    discarded_line_nonempty: bool,
    skip_next_lf: bool,
    completed: bool,
    successfully_completed: bool,
}

impl ClientVisibleStreamCompletionTracker {
    pub fn observe_chunk(&mut self, chunk: &[u8]) -> bool {
        self.observe_chunk_terminal_end(chunk);
        self.completed
    }

    pub fn successful_completion(&self) -> bool {
        self.successfully_completed
    }

    pub fn observed_terminal(&self) -> bool {
        self.completed
    }

    fn observe_chunk_terminal_end(&mut self, chunk: &[u8]) -> Option<usize> {
        self.observe_chunk_terminal_end_with_policy(chunk, SseTerminalPolicy::AnyKnown)
    }

    pub fn observe_anthropic_message_stop(&mut self, chunk: &[u8]) -> bool {
        self.observe_anthropic_message_stop_terminal_end(chunk);
        self.completed
    }

    pub fn observe_anthropic_message_stop_terminal_end(&mut self, chunk: &[u8]) -> Option<usize> {
        self.observe_chunk_terminal_end_with_policy(chunk, SseTerminalPolicy::AnthropicMessageStop)
    }

    fn observe_chunk_terminal_end_with_policy(
        &mut self,
        chunk: &[u8],
        policy: SseTerminalPolicy,
    ) -> Option<usize> {
        if self.completed {
            return None;
        }
        if chunk.is_empty() {
            return None;
        }

        for (index, byte) in chunk.iter().enumerate() {
            self.record_bytes = self.record_bytes.saturating_add(1);
            if self.record_bytes > SSE_TERMINAL_DETECTOR_MAX_RECORD_BYTES
                && !self.dropping_oversized_record
            {
                self.dropping_oversized_record = true;
                self.discarded_line_nonempty = !self.line_buffer.is_empty();
                self.line_buffer.clear();
                self.reset_current_event();
            }

            if self.skip_next_lf {
                self.skip_next_lf = false;
                if *byte == b'\n' {
                    continue;
                }
            }

            if self.dropping_oversized_record {
                match *byte {
                    b'\n' => self.finish_discarded_line(),
                    b'\r' => {
                        self.finish_discarded_line();
                        self.skip_next_lf = true;
                    }
                    _ => self.discarded_line_nonempty = true,
                }
                continue;
            }

            match *byte {
                b'\n' => self.finish_line(policy),
                b'\r' => {
                    self.finish_line(policy);
                    self.skip_next_lf = true;
                }
                _ => self.line_buffer.push(*byte),
            }

            if self.completed {
                let terminal_end = if *byte == b'\r' && chunk.get(index + 1) == Some(&b'\n') {
                    index + 2
                } else {
                    index + 1
                };
                return Some(terminal_end);
            }
        }

        None
    }

    fn finish_line(&mut self, policy: SseTerminalPolicy) {
        let line = std::mem::take(&mut self.line_buffer);
        let Ok(line) = std::str::from_utf8(&line) else {
            self.reset_current_event();
            return;
        };
        let line = line.trim();

        if line.is_empty() {
            self.completed = self.current_event_is_terminal(policy);
            if self.completed {
                self.successfully_completed = self.current_event_is_successful();
            }
            self.reset_current_event();
            self.record_bytes = 0;
            return;
        }

        if let Some(event_type) = line.strip_prefix("event:").map(str::trim) {
            self.event_type = Some(event_type.to_string());
            return;
        }

        if let Some(data) = line.strip_prefix("data:").map(str::trim) {
            if data.is_empty() {
                return;
            }
            if self.has_data_payload {
                self.data_payload.push('\n');
            }
            self.data_payload.push_str(data);
            self.has_data_payload = true;
        }
    }

    fn finish_discarded_line(&mut self) {
        if !self.discarded_line_nonempty {
            self.dropping_oversized_record = false;
            self.record_bytes = 0;
            self.reset_current_event();
        }
        self.discarded_line_nonempty = false;
    }

    fn current_event_is_terminal(&self, policy: SseTerminalPolicy) -> bool {
        match policy {
            SseTerminalPolicy::AnyKnown => {
                self.event_type
                    .as_deref()
                    .is_some_and(is_terminal_sse_event_type)
                    || (self.has_data_payload && sse_data_payload_is_terminal(&self.data_payload))
            }
            SseTerminalPolicy::AnthropicMessageStop => {
                let payload_type = self
                    .has_data_payload
                    .then(|| serde_json::from_str::<serde_json::Value>(&self.data_payload).ok())
                    .flatten()
                    .and_then(|value| {
                        value
                            .get("type")
                            .and_then(serde_json::Value::as_str)
                            .map(ToOwned::to_owned)
                    });
                payload_type.as_deref() == Some("message_stop")
                    && self
                        .event_type
                        .as_deref()
                        .is_none_or(|event_type| event_type == "message_stop")
            }
        }
    }

    fn reset_current_event(&mut self) {
        self.event_type = None;
        self.data_payload.clear();
        self.has_data_payload = false;
    }

    fn current_event_is_successful(&self) -> bool {
        let payload = self
            .has_data_payload
            .then(|| serde_json::from_str::<Value>(&self.data_payload).ok())
            .flatten();
        let payload_type = payload
            .as_ref()
            .and_then(|value| value.get("type"))
            .and_then(Value::as_str);
        if [self.event_type.as_deref(), payload_type]
            .into_iter()
            .flatten()
            .any(|kind| matches!(kind, "response.failed" | "response.incomplete" | "error"))
        {
            return false;
        }
        if payload
            .as_ref()
            .and_then(|value| value.pointer("/response/status"))
            .and_then(Value::as_str)
            .is_some_and(|status| status != "completed")
        {
            return false;
        }
        self.data_payload == "[DONE]"
            || matches!(
                payload_type.or(self.event_type.as_deref()),
                Some("message_stop" | "response.completed")
            )
    }
}

pub fn is_terminal_sse_event_type(event_type: &str) -> bool {
    matches!(
        event_type,
        "message_stop" | "response.completed" | "response.failed" | "response.incomplete" | "error"
    )
}

pub fn sse_data_payload_is_terminal(data: &str) -> bool {
    data == "[DONE]"
        || serde_json::from_str::<serde_json::Value>(data).is_ok_and(|value| {
            value
                .get("type")
                .and_then(serde_json::Value::as_str)
                .is_some_and(is_terminal_sse_event_type)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk_observes_terminal(chunk: &[u8]) -> bool {
        let mut tracker = ClientVisibleStreamCompletionTracker::default();
        tracker.observe_chunk(chunk)
    }

    #[test]
    fn detects_client_visible_sse_terminal_events() {
        assert!(chunk_observes_terminal(b"data: [DONE]\n\n"));
        assert!(chunk_observes_terminal(
            b"event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
        ));
        assert!(chunk_observes_terminal(
            b"event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{}}\n\n"
        ));
        assert!(chunk_observes_terminal(
            b"event: response.failed\ndata: {\"type\":\"response.failed\",\"response\":{\"status\":\"failed\"}}\n\n"
        ));
        assert!(!chunk_observes_terminal(
            b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\"}\n\n"
        ));
    }

    #[test]
    fn detects_client_visible_sse_terminal_events_across_chunks() {
        let mut tracker = ClientVisibleStreamCompletionTracker::default();
        assert!(!tracker.observe_chunk(b"data: [DO"));
        assert!(!tracker.observe_chunk(b"NE]\n"));
        assert!(tracker.observe_chunk(b"\n"));

        let mut tracker = ClientVisibleStreamCompletionTracker::default();
        assert!(!tracker.observe_chunk(b"event: response.comp"));
        assert!(!tracker.observe_chunk(b"leted\r\n"));
        assert!(tracker
            .observe_chunk(b"data: {\"type\":\"response.completed\",\"response\":{}}\r\n\r\n"));
    }

    #[test]
    fn client_visible_terminal_tracker_reports_the_exact_record_boundary() {
        let message_stop = b"event: message_stop\r\ndata: {\"type\":\"message_stop\"}\r\n\r\n";
        let trailing_error =
            b"event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"api_error\"}}\n\n";
        let chunk = [message_stop.as_slice(), trailing_error.as_slice()].concat();
        let mut tracker = ClientVisibleStreamCompletionTracker::default();

        assert_eq!(
            tracker.observe_chunk_terminal_end(&chunk),
            Some(message_stop.len())
        );
        assert!(tracker.completed);
    }

    #[test]
    fn anthropic_terminal_tracker_ignores_non_message_stop_terminals() {
        let mut tracker = ClientVisibleStreamCompletionTracker::default();

        assert!(!tracker.observe_anthropic_message_stop(b"data: [DONE]\n\n"));
        assert!(!tracker.observe_anthropic_message_stop(
            b"event: response.completed\ndata: {\"type\":\"response.completed\"}\n\n"
        ));
        assert!(tracker.observe_anthropic_message_stop(
            b"event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
        ));
    }

    #[test]
    fn terminal_tracker_caps_multiline_record_and_resumes_after_boundary() {
        let line = b"data: short-payload\r\n";
        let repeated = SSE_TERMINAL_DETECTOR_MAX_RECORD_BYTES / line.len() + 2;
        let oversized_record = line.repeat(repeated);
        let mut tracker = ClientVisibleStreamCompletionTracker::default();

        assert!(!tracker.observe_anthropic_message_stop(&oversized_record));
        assert!(tracker.dropping_oversized_record);
        assert!(tracker.line_buffer.is_empty());
        assert!(tracker.data_payload.is_empty());

        assert!(!tracker.observe_anthropic_message_stop(b"\r\n"));
        assert!(!tracker.dropping_oversized_record);
        assert!(tracker.observe_anthropic_message_stop(
            b"event: message_stop\r\ndata: {\"type\":\"message_stop\"}\r\n\r\n"
        ));
    }
}
