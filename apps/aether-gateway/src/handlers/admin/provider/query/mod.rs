//! `/api/admin/provider-query` — a shim over `aether_admin_provider::query`.
//!
//! The body extraction, the canned `4xx` bodies, the model-catalogue probe, the
//! local model test and the route dispatcher all live in the crate now.
//!
//! What is left is the one spelling the rest of the app still writes:
//! `provider::query::{models, payload, response}`. Wave 6 moved the dispatcher
//! out, so there is no app-side behaviour here any more. `?` converts the crate's
//! `ContractError` through the app's `From` impl, so those call sites did not
//! change either.
