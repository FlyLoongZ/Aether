//! The data-state lane, kept out of the admin host trait.
//!
//! [`crate::AdminHostCore`] names the data-layer operations the admin routes call, one method
//! each, so an admin handler cannot reach an operation no admin route needs. The public and
//! backup families are a different shape: they own hundreds of operations behind their own host
//! traits and spell them `state.data().<x>(..)`. Folding those into one trait would turn the
//! admin host into the app-wide data surface, so the accessor lives here instead, as a trait no
//! admin handler has the bound for: [`AdminHostCore`](crate::AdminHostCore) deliberately does
//! not require it, and adding it to an admin family's bounds would be a visible regression, not
//! an accident.
//!
//! [`AdminData`] stays a transparent wrapper over the concrete data state, so the concrete type
//! is named once here and once in the app's `impl`, and never in a host trait. The name is the
//! one the admin host used before the admin surface was narrowed; it is kept so the public
//! families' call sites, docs and manifests keep reading the same.

use std::ops::Deref;

use aether_gateway_data::GatewayDataState;

/// The data layer as a family host sees it: repositories, caches and request-scoped data.
///
/// Transparent over `GatewayDataState`, so a `&GatewayDataState` and a `&AdminData` are the
/// same pointer and the data state's own methods are reachable without a second hop.
#[repr(transparent)]
pub struct AdminData(GatewayDataState);

impl AdminData {
    /// Reinterpret a shared data-layer reference as the family view.
    ///
    /// `AdminData` is `repr(transparent)` over `GatewayDataState` and carries no extra state,
    /// so the cast preserves layout and provenance.
    pub fn from_ref(state: &GatewayDataState) -> &Self {
        // SAFETY: `AdminData` is a transparent single-field wrapper.
        unsafe { &*(state as *const GatewayDataState as *const Self) }
    }
}

impl Deref for AdminData {
    type Target = GatewayDataState;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// The data-state lane the public and backup families speak.
///
/// Not a supertrait of [`crate::AdminHostCore`], and not implemented as one: the admin surface
/// gets named operations, the public and backup families get the handle they already build their
/// own traits on. An admin crate that wants this bound has to write it down, which is the review
/// signal the narrowing exists for.
pub trait AdminDataAccess {
    /// The data layer this process runs on.
    fn data(&self) -> &AdminData;
}
