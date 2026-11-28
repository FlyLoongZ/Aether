//! Gemini provider streaming integration scenarios migrated out of the gateway
//! crate.
//!
//! The bodies and assertions are the gateway suite's own; only the fixtures
//! moved to the public `testkit` surface.

#![allow(unused_imports)]

use std::sync::{Arc, Mutex};

use aether_contracts::headers::TRACE_ID_HEADER;
use aether_data_contracts::repository::auth::StoredAuthApiKeySnapshot;
use aether_data_contracts::repository::candidate_selection::StoredMinimalCandidateSelectionRow;
use aether_data_contracts::repository::candidates::{
    RequestCandidateReadRepository, RequestCandidateStatus,
};
use aether_data_contracts::repository::provider_catalog::{
    StoredProviderCatalogEndpoint, StoredProviderCatalogKey, StoredProviderCatalogProvider,
};
use aether_data_memory::auth::InMemoryAuthApiKeySnapshotRepository;
use aether_data_memory::candidate_selection::InMemoryMinimalCandidateSelectionReadRepository;
use aether_data_memory::candidates::InMemoryRequestCandidateRepository;
use aether_data_memory::provider_catalog::InMemoryProviderCatalogReadRepository;
use aether_gateway::build_router_with_state;
use axum::body::Body;
use axum::extract::Request;
use axum::response::Response;
use axum::routing::any;
use axum::Router;
use http::header::HeaderValue;
use http::StatusCode;
use serde_json::json;

mod ai_execute_support;

use ai_execute_support::{start_server, strip_sse_keepalive_comments};

#[path = "ai_execute_stream_provider_gemini/local_chat.rs"]
mod local_chat;
