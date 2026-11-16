//! The global-model read models: the list page, the detail page, the providers
//! page and the "what can be routed" catalogue.
//!
//! Split the way the app split it — `helpers` (the one shared lookup and the price
//! range), `payloads` (list/detail), `providers` (providers and catalogue) — so
//! the diff against `handlers/admin/model/global/` stays line-for-line.

mod helpers;
mod payloads;
mod providers;

pub(crate) use helpers::resolve_admin_global_model_by_id_or_err;
pub(crate) use payloads::{
    build_admin_global_model_payload, build_admin_global_model_response,
    build_admin_global_models_payload,
};
pub(crate) use providers::{
    build_admin_global_model_providers_payload, build_admin_model_catalog_payload,
};
