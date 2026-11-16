//! The proxy's WebSocket wire contracts.
//!
//! Three lanes speak three dialects over the same transport: Codex Live, OpenAI
//! Realtime, and the OpenAI Responses frame relay. What they have in common is
//! that none of them touches gateway state — a dialect is a set of accepted
//! event names, a validation rule for each field the peer may set, and a
//! terminal-observation fold. That is why they can live below the binary even
//! though the session loops that drive them cannot: the loops hold the state, the
//! dialects only hold the vocabulary.
//!
//! [`session`] is the exception in shape and the same in spirit: the frame
//! ceilings and write deadlines every lane shares, so a lane cannot quietly
//! drift into a resource-exhaustion hole.

pub mod live;
pub mod observation;
pub mod realtime;
pub mod relay_policy;
pub mod responses_frame;
pub mod session;
