//! The module switch: which config key a module's on/off lives under, and how to read it.
//!
//! `aether-domain-system`'s `modules` module holds the same key map, but its reader
//! takes its own `AdminModuleDefinition` and answers an `AdminAppState<'_, H>`,
//! neither of which a public read surface can reach. The pair is spelled here for a
//! module name, with the same four special keys and the same cache windows as
//! `SystemConfigSource::read_system_config_value`.
//!
//! `REFERRAL_ENABLED_CONFIG_KEY` names an app-owned subsystem that cannot be named
//! here, so the literal is copied; a rename has to reach both.

use aether_contracts::ContractError;
use aether_notification::dispatch::IMPORTANT_NOTIFICATION_ENABLED_KEY;
use aether_system_config::system_config_bool;

use crate::CatalogHost;

/// The config key a module's enable switch lives under.
pub fn module_enabled_config_key(module_name: &str) -> String {
    match module_name {
        "model_directives" => {
            aether_ai_formats::system_features::ENABLE_MODEL_DIRECTIVES_CONFIG_KEY.to_string()
        }
        "important_notification" => IMPORTANT_NOTIFICATION_ENABLED_KEY.to_string(),
        _ => format!("module.{module_name}.enabled"),
    }
}

/// Whether a module is switched on, given that it is available at all.
pub async fn read_module_enabled<H>(
    state: &H,
    module_name: &str,
    available: bool,
) -> Result<bool, ContractError>
where
    H: CatalogHost,
{
    if !available {
        return Ok(false);
    }
    let enabled_value = state
        .read_system_config_json_value(&module_enabled_config_key(module_name))
        .await?;
    Ok(system_config_bool(enabled_value.as_ref(), false))
}
