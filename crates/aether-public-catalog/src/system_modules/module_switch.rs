//! The module switch: which config key a module's on/off lives under, and how to read it.
//!
//! `aether-admin-system`'s `modules` module holds the same key map, but its reader
//! takes its own `AdminModuleDefinition` and answers an `AdminAppState<'_, H>`,
//! neither of which a public read surface can reach. The pair is spelled here for a
//! module name, with the same four special keys, the same
//! `important_notification` → `notification_email` fallback, and the same cache
//! windows as `SystemConfigSource::read_system_config_value`.
//!
//! `S3_BACKUP_ENABLED_KEY` and `REFERRAL_ENABLED_CONFIG_KEY` name app-owned
//! subsystems that cannot be named here, so the literals are copied; a rename has to
//! reach both.

use aether_contracts::ContractError;
use aether_notification::dispatch::{
    IMPORTANT_NOTIFICATION_ENABLED_KEY, LEGACY_NOTIFICATION_EMAIL_ENABLED_KEY,
};
use aether_system_config::system_config_bool;

use crate::CatalogHost;

/// The referral module's enable switch, shared with the referral reward settings.
///
/// The literal is spelled here rather than imported: its other holders are
/// `aether_admin_system::modules`' registry (which answers an
/// `AdminAppState<'_, H>`) and the reward settings reader, neither of which a
/// public read surface can reach.
const REFERRAL_ENABLED_CONFIG_KEY: &str = "referral_enabled";

/// The S3 backup module's enable switch.
///
/// The backup subsystem owns this key (`aether_gateway_backup::S3_BACKUP_ENABLED_KEY`),
/// but this crate cannot name it: the backup crate is the app's, not a public read
/// surface's. A rename has to reach both, as the module header says.
const S3_BACKUP_ENABLED_KEY: &str = "backup_s3_enabled";

/// The config key a module's enable switch lives under.
pub fn module_enabled_config_key(module_name: &str) -> String {
    match module_name {
        "model_directives" => {
            aether_ai_formats::system_features::ENABLE_MODEL_DIRECTIVES_CONFIG_KEY.to_string()
        }
        "important_notification" => IMPORTANT_NOTIFICATION_ENABLED_KEY.to_string(),
        "s3_backup" => S3_BACKUP_ENABLED_KEY.to_string(),
        // 邀请返利入口与实际奖励共用系统设置，避免两个开关互相脱节。
        "referral" => REFERRAL_ENABLED_CONFIG_KEY.to_string(),
        _ => format!("module.{module_name}.enabled"),
    }
}

/// Whether a module is switched on, given that it is available at all.
/// `important_notification` falls back to the legacy `notification_email` switch when
/// the current key was never written, so an install that only set the old one does not
/// read as "off".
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
    let enabled_value = if module_name == "important_notification" && enabled_value.is_none() {
        state
            .read_system_config_json_value(LEGACY_NOTIFICATION_EMAIL_ENABLED_KEY)
            .await?
    } else {
        enabled_value
    };
    Ok(system_config_bool(enabled_value.as_ref(), false))
}
