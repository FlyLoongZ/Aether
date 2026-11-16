//! Re-export of the pure same-format provider request body / URL builders that
//! now live in `aether-ai-planner`.
//!
//! The bodies moved verbatim; this module exists only so the
//! `passthrough::provider::request::…` call sites keep their name.

pub(super) use aether_ai_planner::passthrough::provider::request::body::{
    build_same_format_provider_request_body_with_compatibility_report, SameFormatBodyBuildInput,
};
pub(super) use aether_ai_planner::passthrough::provider::request::url::build_same_format_upstream_url;
