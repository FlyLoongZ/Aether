//! The vocabulary every provider admin route shares.
//!
//! [`paths`] holds the route-path parsers, pure string slicing. [`payloads`] holds the request
//! bodies, which the app's `handlers/admin/request/**` still names, so they are `pub`. [`support`]
//! holds the constants and pure helpers (transfer limits, billing types, the pool config
//! re-export), and [`model_test_capabilities`] says what the model-test surface advertises.
//!
//! [`key_write`] is the provider-key CAS builder, which both `write/keys/` and `oauth/` need.
//! [`patch`] is internal: the "which fields did the client send" machinery the patches in
//! [`payloads`] are built on. The app's `handlers/admin/provider/shared` re-exports this module,
//! so the import sites kept their spelling.

pub mod key_write;
pub mod model_test_capabilities;
pub mod paths;
pub mod payloads;
pub mod support;

mod image_capabilities;
mod patch;

pub use self::patch::{
    deserialize_optional_f64_from_number_or_string, AdminJsonFieldState, AdminJsonObjectPatch,
    AdminTypedObjectPatch,
};
