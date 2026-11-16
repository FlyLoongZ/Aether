//! Codex model catalog fetching and caching.
//!
//! The implementation lives in `aether_model_fetch::codex_catalog`; re-exported
//! here so the gateway keeps using `crate::model_fetch::…` paths.

pub(crate) use aether_model_fetch::{
    codex_catalog_credential_scope_from_stored_key, read_codex_management_catalog,
    store_codex_management_catalog, CodexCatalogRuntime,
};
