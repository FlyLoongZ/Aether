//! 每个客户端的发布源、校验规则、缓存键与画像发布方式。
//!
//! 这份描述是纯数据：刷新逻辑本身与客户端无关，见 [`crate::worker`]。

use std::time::Duration;

use aether_task_runtime::registry::{
    TASK_KEY_CLAUDE_CODE_CLIENT_PROFILE, TASK_KEY_CODEX_CLIENT_PROFILE, TASK_KEY_XAI_CLIENT_PROFILE,
};

use crate::consts::PROFILE_REFRESH_INTERVAL;

/// 单个 CLI 客户端的发布源、校验规则、缓存与运行时画像发布方式。
#[derive(Clone, Copy)]
pub struct CliClientProfileSpec {
    /// 日志中的客户端标识。
    pub(crate) client: &'static str,
    /// 官方 npm stable 标签的发布元数据地址。
    pub(crate) release_endpoint: &'static str,
    pub(crate) stable_channel: Option<&'static str>,
    pub(crate) refresh_interval: Duration,
    pub(crate) package_name: &'static str,
    /// 同一发布必须同时携带的平台二进制包。
    pub(crate) platform_targets: &'static [&'static str],
    /// 根据包名、平台与版本给出期望的 optionalDependencies 条目。
    pub(crate) platform_dependency: fn(&str, &str, &str) -> (String, String),
    pub(crate) cache_key: &'static str,
    pub(crate) refresh_env: &'static str,
    pub(crate) fixed_version_env: &'static str,
    pub(crate) task_key: &'static str,
    pub(crate) active_version: fn() -> String,
    pub(crate) publish_version: fn(&str) -> Result<(), &'static str>,
}

impl CliClientProfileSpec {
    pub fn task_key(&self) -> &'static str {
        self.task_key
    }

    pub fn client_name(&self) -> &'static str {
        self.client
    }
}

fn codex_platform_dependency(package: &str, target: &str, version: &str) -> (String, String) {
    (
        format!("{package}-{target}"),
        format!("npm:{package}@{version}-{target}"),
    )
}

/// Claude Code 与 Grok 的平台包只声明裸版本号，不带 `npm:` 别名。
pub(crate) fn claude_code_platform_dependency(
    package: &str,
    target: &str,
    version: &str,
) -> (String, String) {
    (format!("{package}-{target}"), version.to_owned())
}

fn publish_codex_version(version: &str) -> Result<(), &'static str> {
    aether_ai_formats::set_codex_cli_version(version).map(|_| ())
}

fn publish_claude_code_version(version: &str) -> Result<(), &'static str> {
    aether_provider_transport::claude_code::set_claude_code_cli_version(version).map(|_| ())
}

fn publish_xai_version(version: &str) -> Result<(), &'static str> {
    aether_provider_transport::xai::set_xai_client_version(version).map(|_| ())
}

pub static CODEX_CLI_PROFILE: CliClientProfileSpec = CliClientProfileSpec {
    client: "codex",
    stable_channel: None,
    refresh_interval: PROFILE_REFRESH_INTERVAL,
    release_endpoint: "https://registry.npmjs.org/@openai%2Fcodex/latest",
    package_name: "@openai/codex",
    platform_targets: &[
        "darwin-arm64",
        "darwin-x64",
        "linux-arm64",
        "linux-x64",
        "win32-arm64",
        "win32-x64",
    ],
    platform_dependency: codex_platform_dependency,
    cache_key: "aether:codex:client-profile:v1",
    refresh_env: "AETHER_CODEX_CLIENT_PROFILE_REFRESH",
    fixed_version_env: "AETHER_CODEX_CLIENT_VERSION",
    task_key: TASK_KEY_CODEX_CLIENT_PROFILE,
    active_version: aether_ai_formats::codex_client_version,
    publish_version: publish_codex_version,
};

/// Claude Code 跟随 npm `latest` 标签，与官方 CLI 默认的自动更新通道一致。
/// 仅 CLI 版本（User-Agent 与 billing cc_version）随发布刷新；Stainless SDK 与运行时
/// 指纹仍由 transport crate 中带版本号的身份模板统一维护。
pub static CLAUDE_CODE_CLI_PROFILE: CliClientProfileSpec = CliClientProfileSpec {
    client: "claude_code",
    stable_channel: None,
    refresh_interval: PROFILE_REFRESH_INTERVAL,
    release_endpoint: "https://registry.npmjs.org/@anthropic-ai%2Fclaude-code/latest",
    package_name: "@anthropic-ai/claude-code",
    platform_targets: &[
        "darwin-arm64",
        "darwin-x64",
        "linux-arm64",
        "linux-x64",
        "linux-arm64-musl",
        "linux-x64-musl",
        "win32-arm64",
        "win32-x64",
    ],
    platform_dependency: claude_code_platform_dependency,
    cache_key: "aether:claude_code:client-profile:v1",
    refresh_env: "AETHER_CLAUDE_CODE_CLIENT_PROFILE_REFRESH",
    fixed_version_env: "AETHER_CLAUDE_CODE_CLIENT_VERSION",
    task_key: TASK_KEY_CLAUDE_CODE_CLIENT_PROFILE,
    active_version: aether_provider_transport::claude_code::claude_code_client_version,
    publish_version: publish_claude_code_version,
};

/// Grok CLI 优先跟随官方 stable 通道，失败时回退 npm `latest`。
pub static XAI_CLI_PROFILE: CliClientProfileSpec = CliClientProfileSpec {
    client: "xai",
    release_endpoint: "https://registry.npmjs.org/@xai-official%2Fgrok/latest",
    stable_channel: Some("https://x.ai/cli/stable"),
    refresh_interval: Duration::from_secs(3 * 60 * 60),
    package_name: "@xai-official/grok",
    platform_targets: &[
        "darwin-arm64",
        "darwin-x64",
        "linux-arm64",
        "linux-x64",
        "win32-arm64",
        "win32-x64",
    ],
    platform_dependency: claude_code_platform_dependency,
    cache_key: "aether:xai:client-profile:v1",
    refresh_env: "AETHER_XAI_CLIENT_PROFILE_REFRESH",
    fixed_version_env: "AETHER_XAI_CLIENT_VERSION",
    task_key: TASK_KEY_XAI_CLIENT_PROFILE,
    active_version: aether_provider_transport::xai::xai_client_version,
    publish_version: publish_xai_version,
};

pub static CLI_PROFILES: &[&CliClientProfileSpec] = &[
    &CODEX_CLI_PROFILE,
    &CLAUDE_CODE_CLI_PROFILE,
    &XAI_CLI_PROFILE,
];
