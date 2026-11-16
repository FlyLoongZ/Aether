//! Compatibility facade for execution stream framing.

use std::io::Error as IoError;

use aether_contracts::StreamFrame;
use axum::body::Bytes;

pub(crate) fn encode_stream_frame_ndjson(frame: &StreamFrame) -> Result<Bytes, IoError> {
    aether_gateway_execution::stream::encode_stream_frame_ndjson(frame)
}
