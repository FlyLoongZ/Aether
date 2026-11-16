//! The two endpoint request bodies: a re-export of
//! `aether_admin_provider::endpoints_admin::payloads`.
//!
//! Wave 5 moved the definitions with the routes. The module stays because two files
//! this wave may not edit name it directly:
//!
//! * `handlers/admin/request/provider/builders.rs` — the create/update endpoint
//!   record builders, which take these as their payload;
//! * `handlers/admin/request/system/import.rs` — the same patch type on the import
//!   path.
//!
//! The five pure projections the module used to wrap (`normalize_endpoint_api_format`,
//! `key_api_formats_without_entry`, `endpoint_key_counts_by_format`,
//! `build_admin_provider_endpoint_response`) are not re-exported: they were one-line
//! forwards to `aether_admin_values::provider::endpoints`, and the two call sites above
//! never named them.

pub(crate) use aether_admin_provider::endpoints_admin::payloads::AdminProviderEndpointUpdatePatch;
