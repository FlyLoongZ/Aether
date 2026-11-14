/// Local alias for the repository-layer auth snapshot type.
///
/// Kept as a module so call sites can keep using `crate::data::auth::…`
/// without owning a separate one-line file.
pub(crate) mod auth {
    pub(crate) use aether_data_contracts::repository::auth::ResolvedAuthApiKeySnapshot as GatewayAuthApiKeySnapshot;
}
pub(crate) mod candidate_selection;
pub(crate) mod candidates;
mod config;
pub(crate) mod decision_trace;
pub(crate) mod state;

#[cfg(test)]
mod tests;

pub use config::GatewayDataConfig;
pub(crate) use state::GatewayDataState;
