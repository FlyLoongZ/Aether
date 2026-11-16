//! The provider admin vocabulary: a shim over `aether-admin-provider::shared`.
//!
//! What is left is [`support`], because `handlers/shared/provider_pool.rs` still
//! spells `crate::handlers::admin::provider::shared::support::…`.
//!
//! `paths` moved whole even though this tree only needs its `crud` third: it is
//! pure string slicing with no dependency, and splitting it would put two parsers
//! for the same URL shape in two crates.

pub(crate) mod support;
