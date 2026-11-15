//! Local alias for the repository-layer auth snapshot type.
//!
//! The data layer and its consumers refer to this snapshot constantly; keeping a
//! short name inside the crate avoids repeating the full contracts path.

pub use aether_data_contracts::repository::auth::ResolvedAuthApiKeySnapshot as GatewayAuthApiKeySnapshot;
