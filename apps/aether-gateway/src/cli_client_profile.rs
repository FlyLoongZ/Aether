//! CLI 客户端画像的宿主侧接线。
//!
//! 规格表、发布源校验、缓存策略、刷新循环体都在 `aether-client-profile`，它们只依赖
//! `RuntimeState`。这一层只保留本宿主独有的两件事：
//!
//! * [`spawn_worker`] — 把刷新循环体挂到本宿主的后台 worker 监管器上；进程归属、
//!   任务指标与实例 id 由 `crate::task_runtime` 提供。
//! * [`spawn_cache_sync`] — 保持以 `AppState` 为入口，并继续在 `lib.rs` 处再导出
//!   [`ClientProfileSyncGuard`]。
//!
//! 其余名字按原路径再导出，调用点因此不需要改动。

use std::sync::Arc;

use crate::AppState;

pub use aether_client_profile::ClientProfileSyncGuard;
pub(crate) use aether_client_profile::{
    prewarm, CliClientProfileSpec, CLAUDE_CODE_CLI_PROFILE, CLI_PROFILES, CODEX_CLI_PROFILE,
    XAI_CLI_PROFILE,
};

/// 每日刷新：进程内单例（含仅 frontdoor 的节点），与集群单例的发布检查任务无关。
pub(crate) fn spawn_worker(
    spec: &'static CliClientProfileSpec,
    app: AppState,
) -> tokio::task::JoinHandle<()> {
    crate::task_runtime::spawn_singleton_worker(app, spec.task_key(), move |app| async move {
        aether_client_profile::run_refresh_loop(spec, Arc::clone(&app.runtime_state)).await
    })
}

/// 每节点同步共享缓存；返回的 guard 被丢弃时任务终止。
pub(crate) fn spawn_cache_sync(app: AppState) -> ClientProfileSyncGuard {
    aether_client_profile::spawn_cache_sync(Arc::clone(&app.runtime_state))
}
