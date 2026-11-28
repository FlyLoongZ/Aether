//! Provider-format local-finalize integration scenarios migrated out of the
//! gateway crate.
//!
//! The bodies and assertions are the gateway suite's own; only the fixtures
//! moved to the public `testkit` surface.

#![allow(unused_imports)]

use std::sync::{Arc, Mutex};

use aether_contracts::headers::TRACE_ID_HEADER;
use aether_gateway::build_router_with_state;
use axum::body::Body;
use axum::extract::Request;
use axum::routing::any;
use axum::Router;
use http::StatusCode;
use serde_json::json;

mod ai_execute_support;

use ai_execute_support::start_server;

#[path = "ai_execute_finalize_local_provider/claude.rs"]
mod claude;
#[path = "ai_execute_finalize_local_provider/gemini.rs"]
mod gemini;
