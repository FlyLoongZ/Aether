//! Fixtures shared by the migrated control admin provider-query integration
//! scenarios.
//!
//! The app-independent fixture bodies live in `control_endpoints_support` (this
//! batch's shared base); this module only re-exports them under the name the
//! provider-query scenarios import.

#![allow(dead_code)]
#![allow(unused_imports)]

#[path = "../control_endpoints_support/mod.rs"]
mod endpoints_support;
pub use endpoints_support::*;
