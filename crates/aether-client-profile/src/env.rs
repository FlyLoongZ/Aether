//! 环境变量开关：是否允许联网刷新，以及运维强制指定的固定版本。

use tracing::warn;

use crate::error::version_sequence;
use crate::spec::CliClientProfileSpec;

/// 只有 `0` / `false` / `off` 才关闭刷新；未设置等同开启。
pub(crate) fn refresh_enabled_from(value: Option<&str>) -> bool {
    !value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off"
        )
    })
}

pub(crate) fn refresh_enabled(spec: &CliClientProfileSpec) -> bool {
    refresh_enabled_from(std::env::var(spec.refresh_env).ok().as_deref())
}

pub(crate) fn fixed_version_from(value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    if value.is_empty() || version_sequence(value).is_err() {
        None
    } else {
        Some(value.to_owned())
    }
}

pub(crate) fn fixed_version_override(spec: &CliClientProfileSpec) -> Option<String> {
    let value = std::env::var(spec.fixed_version_env).ok()?;
    let version = fixed_version_from(Some(&value));
    if version.is_none() {
        warn!(
            event_name = "cli_client_profile_fixed_version_invalid",
            client = spec.client,
            env = spec.fixed_version_env,
            "fixed CLI client version is invalid; using cached or built-in profile"
        );
    }
    version
}
