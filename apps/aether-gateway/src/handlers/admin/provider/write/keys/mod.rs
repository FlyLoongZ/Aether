//! The key writers: a shim over `aether_admin_provider::write::keys`.
//!
//! Every name below is spelled by a module this wave may not edit:
//!
//! * `handlers/admin/request/provider/builders.rs` — the four `AppState`
//!   forwarders the key routes deref into;
//! * `handlers/admin/request/provider/tasks.rs` and
//!   `handlers/admin/request/system/import.rs` — the batch patch, the
//!   patch-with-existing-keys builder and the CAS envelope;
//! * `handlers/admin/provider/endpoint_keys/mutations/update.rs` — the
//!   immediate-model-fetch decision and the CAS envelope.
//!
//! `build_provider_catalog_key_admin_cas_update` is imported from
//! `aether_admin_provider::shared::key_write`, not from `write::keys`: it moved
//! out of this tree because `oauth/provisioning.rs` and the system importer call it
//! too, which is the edge that made `write ↔ oauth` cyclic. When wave 4b lands,
//! those three call sites should import the `shared::key_write` path directly and
//! this re-export can go.

pub(crate) use aether_admin_provider::shared::key_write::build_provider_catalog_key_admin_cas_update;

pub(crate) use aether_admin_provider::write::keys::build_admin_update_provider_key_record_with_existing_keys;
