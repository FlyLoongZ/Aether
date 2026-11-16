//! The two `/api/modules/**` user-facing status payloads, plus the key vocabulary
//! the admin key list renders.
//!
//! `apps/aether-gateway/src/handlers/public/system_modules_helpers/` moved here
//! whole — `capabilities.rs`, `keys_grouped.rs`, `modules.rs` and the
//! `module_switch.rs` that used to be `handlers/shared/module_status.rs`. The
//! directory shape is the app's; `system.rs` (a one-line file holding nothing) is
//! gone.

#[path = "system_modules/capabilities.rs"]
mod capabilities;
#[path = "system_modules/keys_grouped.rs"]
mod keys_grouped;
#[path = "system_modules/module_switch.rs"]
mod module_switch;
#[path = "system_modules/modules.rs"]
mod modules;

pub use self::capabilities::{
    enabled_key_capability_short_names, PublicCapabilityDefinition, PUBLIC_CAPABILITY_DEFINITIONS,
};
pub use self::keys_grouped::build_admin_keys_grouped_by_format_payload;
pub use self::module_switch::{module_enabled_config_key, read_module_enabled};
pub use self::modules::{
    build_public_auth_modules_status_payload, build_public_user_modules_status_payload,
    oauth_module_config_is_valid,
};
