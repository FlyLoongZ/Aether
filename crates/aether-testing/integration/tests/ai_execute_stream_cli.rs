//! CLI streaming integration scenarios migrated out of the gateway crate.
//!
//! The bodies and assertions are the gateway suite's own; only the fixtures
//! moved to the public `testkit` surface.

#![allow(unused_imports)]

use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use aether_contracts::headers::{EXECUTION_PATH_HEADER, TRACE_ID_HEADER};
use aether_gateway::{build_router_with_state, UsageRuntimeConfig};
use axum::body::{to_bytes, Body, Bytes};
use axum::extract::Request;
use axum::response::Response;
use axum::routing::any;
use axum::{Json, Router};
use http::header::HeaderValue;
use http::StatusCode;
use serde_json::json;

mod ai_execute_support;

use ai_execute_support::{
    start_server, strip_sse_keepalive_comments, EXECUTION_PATH_EXECUTION_RUNTIME_SYNC,
};

#[path = "ai_execute_stream_cli/compact.rs"]
mod compact;
#[path = "ai_execute_stream_cli/direct.rs"]
mod direct;
