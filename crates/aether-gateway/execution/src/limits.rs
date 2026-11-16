pub const MAX_ERROR_BODY_BYTES: usize = 16_384;
pub const MAX_STREAM_PREFETCH_FRAMES: usize = 5;
pub const MAX_STREAM_PREFETCH_BYTES: usize = 16_384;

// Usage/audit captures are secondary copies of the stream.  Keep a hard
// ceiling even when the configurable "full" record level is otherwise
// unbounded; this does not limit bytes forwarded to the client.
pub const MAX_STREAM_BODY_CAPTURE_BYTES: usize = 64 * 1024 * 1024;
