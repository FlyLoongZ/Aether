//! CLI 客户端画像的统一发布、官方版本刷新与每节点缓存同步。
//!
//! 每个客户端由一份 [`CliClientProfileSpec`] 描述：官方 npm 发布源、平台包校验规则、
//! 运行时缓存键、环境变量开关与画像发布函数。刷新逻辑本身与客户端无关。
//!
//! 整个 crate 与宿主无关：所有入口只接收 `&RuntimeState` / `Arc<RuntimeState>`。
//! 进程归属策略——集群单例监管、任务指标、实例 id——留在调用方，见
//! [`run_refresh_loop`]：它只提供循环体，由宿主挂到自己的 worker 监管器上。

mod cache;
mod consts;
mod env;
mod error;
mod release;
mod spec;
mod worker;

pub use spec::{
    CliClientProfileSpec, CLAUDE_CODE_CLI_PROFILE, CLI_PROFILES, CODEX_CLI_PROFILE, XAI_CLI_PROFILE,
};
pub use worker::{prewarm, run_refresh_loop, spawn_cache_sync, ClientProfileSyncGuard};

#[cfg(test)]
mod tests;
