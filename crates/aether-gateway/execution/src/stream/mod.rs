//! Execution stream protocol codecs.

pub mod capture_budget;
mod client_visible_completion;
pub mod commit_policy;
pub mod error;
pub mod error_status;
pub mod failure_report;
pub mod image_sync_progress;
mod ndjson;
pub mod post_stop_reader;
pub mod sse_boundary;
pub mod sse_control_filter;
pub mod submission;
pub mod usage_fallback;

pub use client_visible_completion::{
    is_terminal_sse_event_type, sse_data_payload_is_terminal, ClientVisibleStreamCompletionTracker,
    SseTerminalPolicy, SSE_TERMINAL_DETECTOR_MAX_RECORD_BYTES,
};
pub use ndjson::{decode_stream_frame_ndjson, encode_stream_frame_ndjson};
