//! `/api/admin/provider-query` — the console's model-catalogue probe and its local model test.
//!
//! [`payload`] and [`response`] are the request-body extraction and the canned `4xx` bodies,
//! both pure. [`models`] is the `query_models` route: fetch every key's catalogue, merge, cache,
//! attach model-test capabilities. [`models::model_test`] executes one synthetic request against
//! a real candidate and reports every attempt.
//!
//! Route dispatch stays in the app: it reads the control-plane decision and logs the rejection,
//! both parts of the app's request lifecycle. This crate owns everything the dispatch calls.

pub mod models;
pub mod payload;
pub mod response;
