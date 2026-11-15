//! Codex turn-metadata vocabulary.
//!
//! A Codex client names the logical turn it is on in one of two shapes: a JSON object under
//! `client_metadata["x-codex-turn-metadata"]`, or that same object JSON-encoded into the
//! `x-codex-turn-metadata` header. Both spell the same three fields, `session_id`, `thread_id`
//! and `turn_id`, so the decoding lives here once.
//!
//! Two consumers read it: the scheduler's client-session scope chain, which needs the session a
//! request belongs to, and the gateway's Codex fingerprint, which needs the identity the client
//! claimed upstream. Both must decode the hint identically or affinity and fingerprint drift
//! apart. Nothing here needs a request, a header map or any runtime state, which is why it is
//! format vocabulary rather than gateway knowledge.

use aether_contracts::handler_values::json_string;
use serde_json::{Map, Value};

/// Codex session/thread/turn identity, as the client spelled it.
///
/// Every field is optional and independent: a client may publish only a thread
/// id, or only a turn id, and each caller applies its own fallback chain for the
/// fields it is missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodexTurnMetadataSignals {
    pub session_id: Option<String>,
    pub thread_id: Option<String>,
    pub turn_id: Option<String>,
}

/// Decode turn metadata from either of its two wire shapes.
///
/// An object is read directly; a string is parsed as JSON first. Anything that
/// is neither, or that fails to parse, yields the empty signal set: a malformed
/// hint must never fail a request whose actual payload is fine.
pub fn codex_turn_metadata_signals(value: Option<&Value>) -> CodexTurnMetadataSignals {
    match value {
        Some(Value::Object(metadata)) => codex_turn_metadata_signals_from_map(metadata),
        Some(Value::String(raw)) => parse_codex_turn_metadata(raw),
        _ => CodexTurnMetadataSignals::default(),
    }
}

/// Decode turn metadata from its JSON-encoded wire shape.
///
/// The header form carries the object as a JSON string, so a caller that only
/// has the raw header value does not need to wrap it in a [`Value`] first.
/// Unparsable input yields the empty signal set for the same reason the
/// [`Value`] entry point does: a hint is never worth failing a request over.
pub fn parse_codex_turn_metadata(raw: &str) -> CodexTurnMetadataSignals {
    serde_json::from_str::<Map<String, Value>>(raw)
        .map(|metadata| codex_turn_metadata_signals_from_map(&metadata))
        .unwrap_or_default()
}

fn codex_turn_metadata_signals_from_map(metadata: &Map<String, Value>) -> CodexTurnMetadataSignals {
    CodexTurnMetadataSignals {
        session_id: json_string(metadata.get("session_id")),
        thread_id: json_string(metadata.get("thread_id")),
        turn_id: json_string(metadata.get("turn_id")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{codex_turn_metadata_signals, parse_codex_turn_metadata, CodexTurnMetadataSignals};

    #[test]
    fn object_shape_is_read_directly() {
        let signals = codex_turn_metadata_signals(Some(&json!({
            "session_id": "session-1",
            "thread_id": "thread-1",
            "turn_id": "turn-1"
        })));

        assert_eq!(signals.session_id.as_deref(), Some("session-1"));
        assert_eq!(signals.thread_id.as_deref(), Some("thread-1"));
        assert_eq!(signals.turn_id.as_deref(), Some("turn-1"));
    }

    #[test]
    fn json_encoded_string_shape_decodes_to_the_same_signals() {
        let raw = json!({
            "session_id": "session-1",
            "thread_id": "thread-1",
            "turn_id": "turn-1"
        })
        .to_string();

        let signals = codex_turn_metadata_signals(Some(&json!(raw)));
        assert_eq!(signals.session_id.as_deref(), Some("session-1"));
        assert_eq!(signals.thread_id.as_deref(), Some("thread-1"));
        assert_eq!(signals.turn_id.as_deref(), Some("turn-1"));

        // The header form hands over the raw string, so the string entry point
        // has to agree with the `Value` one on the same bytes.
        assert_eq!(parse_codex_turn_metadata(&raw), signals);
    }

    #[test]
    fn missing_metadata_yields_empty_signals() {
        assert_eq!(
            codex_turn_metadata_signals(None),
            CodexTurnMetadataSignals::default()
        );
        assert_eq!(
            codex_turn_metadata_signals(Some(&json!(42))),
            CodexTurnMetadataSignals::default()
        );
        assert_eq!(
            codex_turn_metadata_signals(Some(&json!("not-json"))),
            CodexTurnMetadataSignals::default()
        );
        assert_eq!(
            codex_turn_metadata_signals(Some(&json!(["session-1"]))),
            CodexTurnMetadataSignals::default()
        );
    }

    #[test]
    fn blank_and_padded_fields_are_normalized() {
        let signals = codex_turn_metadata_signals(Some(&json!({
            "session_id": "  session-1  ",
            "thread_id": "   ",
            "turn_id": 7
        })));

        assert_eq!(signals.session_id.as_deref(), Some("session-1"));
        assert_eq!(signals.thread_id, None);
        assert_eq!(signals.turn_id, None);
    }
}
