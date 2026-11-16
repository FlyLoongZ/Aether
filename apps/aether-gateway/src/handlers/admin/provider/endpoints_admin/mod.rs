//! `/api/admin/endpoints/**` — the two wire types the untouched trees still spell.
//!
//! The route bodies and their dispatcher live in
//! `aether_admin_provider::endpoints_admin`; `aether-admin-endpoint` calls the crate
//! directly, so nothing in this app routes through here. What is left is one path:
//! `handlers/admin/request/{provider/builders,system/import}.rs` spell
//! `provider::endpoints_admin::payloads::{AdminProviderEndpointCreateRequest,
//! AdminProviderEndpointUpdatePatch}`. The types live in the crate and are
//! re-exported, which is what keeps those two call sites compiling; the module can go
//! the moment they name the crate themselves.

pub(crate) mod payloads;
