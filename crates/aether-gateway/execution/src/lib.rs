//! Gateway execution request-lifecycle components.
//!
//! This crate starts with transport-independent stream framing, bounded
//! execution limits, and the vocabulary of one provider attempt's accounting
//! lifecycle. Planner, executor, and response-finalization adapters can migrate
//! behind this boundary without making the binary their owner.

pub mod attempt_lifecycle;
mod limits;
pub mod local_effects;
pub mod stream;

pub use limits::{
    MAX_ERROR_BODY_BYTES, MAX_STREAM_BODY_CAPTURE_BYTES, MAX_STREAM_PREFETCH_BYTES,
    MAX_STREAM_PREFETCH_FRAMES,
};
