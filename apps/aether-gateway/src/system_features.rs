//! App-side entry points for the model-directive policy.
//!
//! The policy itself is pure config interpretation and now lives in
//! `aether_ai_formats::system_features`; what stays here is the one function
//! that needs host state — reading the two config keys off `AppState`.

use tracing::warn;

use crate::state::AppState;

pub(crate) use aether_ai_formats::system_features::{
    model_directive_policy_snapshot_from_config_reads, ModelDirectivePolicySnapshot,
    ENABLE_MODEL_DIRECTIVES_CONFIG_KEY, MODEL_DIRECTIVES_CONFIG_KEY,
};

/// Loads the model-directive policy from system configuration.
///
/// Replaces the old `ModelDirectivePolicySnapshot::load`, which had to be an
/// inherent method while the type lived in this binary. A failed read is logged
/// and degrades to the default (directives disabled) rather than failing the
/// request; with directives disabled a model name is taken literally.
pub(crate) async fn load_model_directive_policy_snapshot(
    state: &AppState,
) -> ModelDirectivePolicySnapshot {
    let (enabled, settings) = tokio::join!(
        state.read_system_config_json_value(ENABLE_MODEL_DIRECTIVES_CONFIG_KEY),
        state.read_system_config_json_value(MODEL_DIRECTIVES_CONFIG_KEY),
    );
    if let Err(error) = &enabled {
        warn!(
            error = ?error,
            "gateway model directives config lookup failed"
        );
    }
    if let Err(error) = &settings {
        warn!(
            error = ?error,
            "gateway model directives detail config lookup failed"
        );
    }
    model_directive_policy_snapshot_from_config_reads(enabled, settings)
}
