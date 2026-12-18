//! Local-finalize CLI integration scenarios migrated out of the gateway crate.
//!
//! The bodies and assertions are the gateway suite's own; only the fixtures
//! moved to the public `testkit` surface (scripted execution runtime closures,
//! `GatewayDataState` testkit builders and `SpawnedServer`).

#![allow(unused_imports)]

use std::sync::{Arc, Mutex};

use aether_contracts::headers::TRACE_ID_HEADER;
use aether_gateway::build_router_with_state;
use axum::body::{to_bytes, Body};
use axum::extract::Request;
use axum::routing::any;
use axum::{Json, Router};
use http::StatusCode;
use serde_json::json;

use aether_integration_tests::support::ai_execute_support::start_server;

mod compact;
mod cross_format;
mod direct;
