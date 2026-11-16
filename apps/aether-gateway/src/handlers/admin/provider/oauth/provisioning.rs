//! OAuth credential provisioning: a shim over
//! `aether_admin_provider::oauth_quota::provisioning`.
//!
//! Wave 4c moved the module — the token-payload → stored-key builder, the
//! duplicate replace-or-create decision, the Codex credential-generation rotation
//! and the pool-score seed — into the crate. Every item is a glob re-export, so
//! the call sites above keep their spelling:
//!
//! * `handlers/admin/mod.rs` re-exports `create_provider_oauth_catalog_key` and
//!   `update_existing_provider_oauth_catalog_key`, which `admin_api.rs` and
//!   `request/provider/oauth.rs` forward to;
//! * `oauth/dispatch/{cookie,cookie_task,import,token_import,batch/*,device/*}`
//!   use the record builders and the token-payload helpers;
//! * `request/system/import.rs` uses `ensure_codex_credential_generation_rotated`;
//! * `handlers/admin/provider/mod.rs` — not editable by this wave — calls
//!   `rotate_codex_credential_generation` from inside the *temporary*
//!   `ProviderHost` method of the same name. That method can now be deleted: the
//!   body lives in the crate, and its two `write/keys/` callers can call
//!   `aether_admin_provider::oauth_quota::provisioning::rotate_codex_credential_generation`
//!   directly.
//!
//! The tests that were in the file (token-payload expiry aliases, the credential
//! rotation's namespace replacement) were pure and moved with it.

pub(crate) use aether_admin_provider::oauth_quota::provisioning::*;
