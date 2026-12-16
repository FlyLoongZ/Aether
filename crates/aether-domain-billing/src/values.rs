//! The value types this family borrows rather than owns.
//!
//! [`AdminWalletMutationOutcome`] is an alias of the data layer's
//! `LocalMutationOutcome`. Re-exported so the handler code keeps spelling it at
//! this crate's root.

pub use aether_gateway_data::LocalMutationOutcome as AdminWalletMutationOutcome;
