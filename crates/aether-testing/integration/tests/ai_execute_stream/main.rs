//! Streaming execution-path integration scenarios migrated out of the gateway
//! crate.
//!
//! The bodies and assertions are the gateway suite's own; only the fixtures
//! moved to the public `testkit` surface (scripted stream runtime closures and
//! `SpawnedServer` upstream mocks).

#![allow(unused_imports)]

use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use aether_contracts::headers::{EXECUTION_PATH_HEADER, TRACE_ID_HEADER};
use aether_gateway::{build_router_with_state, AppState};
use axum::body::{to_bytes, Body, Bytes};
use axum::extract::Request;
use axum::response::Response;
use axum::routing::any;
use axum::{Json, Router};
use http::header::HeaderValue;
use http::StatusCode;
use serde_json::json;

use aether_integration_tests::support::ai_execute_support::{
    start_server, strip_sse_keepalive_comments, wait_until, EXECUTION_PATH_EXECUTION_RUNTIME_STREAM,
};

mod decision;
mod image;
mod pii_redaction;
