use std::sync::{Arc, Mutex};

use axum::body::Body;

use axum::routing::any;
use axum::{extract::Request, Router};

use http::StatusCode;
use serde_json::json;

use crate::constants::TRACE_ID_HEADER;

use super::{build_router_with_state, start_server};

mod claude;
mod gemini;
