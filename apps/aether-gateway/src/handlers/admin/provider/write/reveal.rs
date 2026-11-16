//! The key reveal and export payloads: a shim over
//! `aether_admin_provider::write::reveal`.
//!
//! Both are called from `handlers/admin/request/provider/builders.rs`, which
//! forwards them to the `endpoint_keys` route bodies (wave 4b). Both hand back a
//! `Result<Value, String>` because the rejection — an Agent Identity credential, a
//! key whose envelope will not open, a non-OAuth key asked to export — is a
//! user-facing detail the route renders as a `400`.
