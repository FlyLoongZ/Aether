//! The provider *record* builders: create, patch, and the fixed-type template reconciler.
//!
//! `create` and `update` turn one request body into a `StoredProviderCatalogProvider`, pure over
//! the payload plus a "is this name taken" read. `template` keeps a fixed-type provider's
//! endpoints in step with the shipped template, using this ledger:
//! ```json
//! {"managed": true, "provider_type": "codex", "item_key": "responses",
//!  "version": 1, "retired": false,
//!  "overrides": ["base_url", "config.upstream_stream_policy"],
//!  "config_keys": ["upstream_stream_policy"]}
//! ```
//! Anything in `overrides` is the operator's and survives; a retired `item_key` is deactivated.

mod create;
pub(crate) mod endpoint;
mod template;
mod update;

pub use self::create::build_admin_create_provider_record;
pub use self::template::{
    apply_admin_fixed_provider_endpoint_template_overrides,
    reconcile_admin_fixed_provider_template_endpoints,
    reconcile_admin_fixed_provider_template_endpoints_after_update,
};
pub use self::update::build_admin_update_provider_record;
