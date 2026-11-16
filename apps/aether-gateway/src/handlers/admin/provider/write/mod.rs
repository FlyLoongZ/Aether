//! The provider write surface: a shim over `aether_admin_provider::write`.
//!
//! Wave 4a moved the whole tree — the provider record builder/patcher, the
//! fixed-type template reconciler and its override ledger, the key record
//! builder/patcher and its batch patch, the CAS envelope, the reveal/export
//! payloads, the two key-list payloads, and the field normalizers.
//!
//! Two things stay here, and both exist only so their spelling survives:
//!
//! * the three submodule re-exports below, so
//!   `handlers/admin/request/provider/{builders,tasks}.rs`,
//!   `handlers/admin/request/system/import.rs`,
//!   `handlers/admin/provider/{endpoint_keys,oauth}/` and
//!   `handlers/admin/mod.rs` kept their `provider::write::…` paths;
//! * `write/keys`'s extra re-export of
//!   `build_provider_catalog_key_admin_cas_update` from
//!   `aether_admin_provider::shared::key_write`, which is where it now lives (§ its
//!   module docs: `oauth/` needs it too, so it cannot stay in this tree).
//!
//! There is deliberately no `write::normalize` shim: no un-moved module ever
//! imported a normalizer — they were only ever used inside `write/`, and their
//! tests moved with them.
//!
//! `write/` was the only directory whose move needed a *new* `ProviderHost`
//! method; see `aether_admin_provider::host` for the three, one of which is
//! explicitly temporary.

pub(crate) mod keys;
pub(crate) mod provider;
pub(crate) mod reveal;
