//! Compatibility facade for execution resource limits.

pub(crate) use aether_gateway_execution::{
    MAX_ERROR_BODY_BYTES, MAX_STREAM_BODY_CAPTURE_BYTES, MAX_STREAM_PREFETCH_BYTES,
    MAX_STREAM_PREFETCH_FRAMES,
};

// Stream frames are newline-delimited JSON. Binary response chunks are base64
// encoded before framing, so this must be larger than the normal 64 MiB raw
// response limit while still bounding an attacker-controlled unterminated line.
pub(crate) const MAX_EXECUTION_STREAM_FRAME_LINE_BYTES: usize = 128 * 1024 * 1024;
