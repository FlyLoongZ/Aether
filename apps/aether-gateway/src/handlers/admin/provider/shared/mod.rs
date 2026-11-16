//! The provider admin vocabulary: a shim over `aether-admin-provider::shared`.
//!
//! Everything this module used to own — the ~55 route-path parsers, the
//! request-body structs, the shared constants, the model-test capabilities —
//! now lives in [`aether_admin_provider::shared`]. What is left here is the two
//! places the app and the crate actually meet:
//!
//! * the three re-exports, so the ~85 `provider::shared::…` import sites across
//!   waves 1–5 kept their spelling;
//! * `put_admin_provider_delete_task`, which writes the *app's* delete-task map
//!   and is called from `provider/delete_task.rs` — a file this wave does not
//!   move.
//!
//! `paths` moved whole even though this wave only needs its `crud` third: it is
//! pure string slicing with no dependency, and splitting it would put two
//! parsers for the same URL shape in two crates.

pub(crate) use aether_admin_provider::shared::payloads;

pub(crate) mod support;
