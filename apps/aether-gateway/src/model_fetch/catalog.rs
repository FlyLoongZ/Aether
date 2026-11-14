//! Codex model catalog fetching and caching.
//!
//! The implementation lives in `aether_model_fetch::codex_catalog`; re-exported
//! here so the gateway keeps using `crate::model_fetch::…` paths.

pub(crate) use aether_model_fetch::{
    codex_catalog_credential_scope_from_stored_key, codex_catalog_targets, load_codex_catalogs,
    normalize_codex_client_version, read_codex_management_catalog, refresh_codex_catalog_target,
    store_codex_management_catalog, CodexCatalogRuntime, CodexCatalogTarget,
    NormalizedCodexClientVersion,
};
