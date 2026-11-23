//! The value types this family borrows rather than owns.
//!
//! Both were briefly defined here while the billing handlers were the only
//! producer. They have since moved down again: [`AdminWalletMutationOutcome`] is
//! an alias of the data layer's `LocalMutationOutcome`, and the callback view is
//! a read model that lives with the other stored-row projections. Re-exported so
//! the handler code keeps spelling them at this crate's root.

pub use aether_gateway_data::{
    GatewayAdminPaymentCallbackView, LocalMutationOutcome as AdminWalletMutationOutcome,
};
