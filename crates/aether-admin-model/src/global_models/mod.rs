//! `/api/admin/models/global` routes: the read half and the write half.
//!
//! The module tree is split as `routes/core/{reads,writes,shared}` because the
//! split is by *decision*: reads answer `503` from a data-layer presence check,
//! writes answer it from a reader+writer check, and both share the same four error
//! envelopes.

mod helpers;
mod routes;

pub(crate) use self::routes::maybe_build_local_admin_global_models_response;
