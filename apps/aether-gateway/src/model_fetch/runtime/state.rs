//! Model-fetch runtime port.
//!
//! The trait lives in `aether_model_fetch`; the gateway implements it for
//! `AppState` (see `state::integrations`). Re-exported here so the rest of the
//! gateway keeps using `crate::model_fetch::ModelFetchRuntimeState`.

pub(crate) use aether_model_fetch::ModelFetchRuntimeState;
