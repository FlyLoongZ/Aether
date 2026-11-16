//! Empty on purpose: the one thing this file carried has moved down.
//!
//! `AppState::store_local_gemini_file_mapping` was a one-line forward to
//! `crate::orchestration::store_local_gemini_file_mapping`, and its only caller
//! was `handlers/admin/features/gemini_files/upload/stage.rs` — which now lives
//! in `aether-admin-features` and calls the body directly
//! (`aether_admin_features::mapping::store_local_gemini_file_mapping`). A host
//! method whose body is one call into another module of the same binary is not a
//! capability, so it was not carried across as a `FeaturesHost` method.
//!
//! The file stays declared because `handlers/admin/request/mod.rs` still says
//! `mod features;` and this wave may not edit that file. It has no items, so it
//! borrows nothing and re-exports nothing.
//!
//! The body it used to reach (`orchestration::report_effects`) keeps its own copy
//! for the request path: the report pipeline calls the same function when a
//! Gemini report names a file. Both copies share the cache key and the TTL with
//! `aether-usage-runtime`, so they cannot drift on the part that matters.
