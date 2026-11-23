//! The provider *key* writers: create, patch, CAS, reveal/export and the two key-list payloads.
//!
//! No route bodies: those live in the app's `endpoint_keys/`, `request/provider/tasks.rs` and
//! `request/system/import.rs`. Every builder returns a `StoredProviderCatalogKey` or a
//! user-facing `String` detail, and the caller decides the status code.
//!
//! `create` and `update` refuse to store a raw API key another key of the same provider holds,
//! and both do it by decrypting the siblings, which is why they take the provider's whole key
//! list: the comparison is over plaintext, and the plaintext exists only after the ring has
//! opened each envelope. `__placeholder__` is skipped, since an OAuth-managed key stores a
//! sentinel there. The Codex credential generation rotates on create always, and on update only
//! when the credential identity changed.

mod batch;
mod create;
mod payload;
mod update;

pub use self::batch::parse_admin_provider_key_batch_update_patch;
pub use self::create::build_admin_create_provider_key_record;
pub use self::payload::build_admin_provider_keys_page_payload;
pub use self::payload::build_admin_provider_keys_payload;
pub use self::update::build_admin_update_provider_key_record;
pub use self::update::{
    admin_provider_key_update_requires_immediate_model_fetch,
    build_admin_update_provider_key_record_with_existing_keys,
};
