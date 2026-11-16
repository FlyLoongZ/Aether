//! 刷新流程与两个后台任务的循环体。
//!
//! 这里没有任何宿主类型：入口只接收 [`RuntimeState`]，进程归属策略（集群单例
//! 监管、指标、实例 id）留在宿主侧。

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use aether_runtime_state::RuntimeState;
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::cache::{publish, restore_cached_profile, sync_cached_profile, CachedProfile};
use crate::consts::{PROFILE_CACHE_TTL, PROFILE_SYNC_INTERVAL};
use crate::env::{fixed_version_override, refresh_enabled};
use crate::error::{version_sequence, ProfileRefreshError};
use crate::release::{build_release_client, fetch_latest_cli_version};
use crate::spec::{CliClientProfileSpec, CLI_PROFILES};

/// 单次刷新：固定版本 → 缓存恢复 → （可选）联网验证 → 发布 → 写缓存。
///
/// 联网抓取被注入为闭包，测试因此不需要真实发布源。
pub(crate) async fn refresh_once_with_fetch<F, Fut>(
    spec: &CliClientProfileSpec,
    runtime: &RuntimeState,
    fixed_version: Option<&str>,
    refresh_is_enabled: bool,
    fetch_latest: F,
) -> Result<String, ProfileRefreshError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<String, ProfileRefreshError>>,
{
    if let Some(version) = fixed_version {
        publish(spec, version)?;
        return Ok(version.to_owned());
    }

    if let Err(error) = restore_cached_profile(spec, runtime).await {
        // 缓存损坏或暂时不可用不应阻断官方版本检查；当前进程继续使用旧画像。
        warn!(
            event_name = "cli_client_profile_cache_restore_failed",
            client = spec.client,
            error = %error,
            "could not restore cached CLI client profile"
        );
    }
    if !refresh_is_enabled {
        return Ok((spec.active_version)());
    }

    let version = fetch_latest().await?;
    // Another publisher may have advanced shared state while the fetch awaited.
    let _ = restore_cached_profile(spec, runtime).await;
    let current = (spec.active_version)();
    if version_sequence(&version)? < version_sequence(&current)? {
        return Err(ProfileRefreshError::Rollback);
    }

    let cached = CachedProfile {
        version: version.clone(),
        verified_at_unix_secs: chrono::Utc::now().timestamp().max(0) as u64,
    };
    let serialized =
        serde_json::to_string(&cached).map_err(|_| ProfileRefreshError::InvalidMetadata)?;
    publish(spec, &version)?;
    if let Err(error) = runtime
        .kv_set(spec.cache_key, serialized, Some(PROFILE_CACHE_TTL))
        .await
    {
        // 本地画像已经完成原子替换；缓存写失败会延迟其他节点同步及下次启动的恢复。
        warn!(
            event_name = "cli_client_profile_cache_write_failed",
            client = spec.client,
            error = %error,
            "published CLI client profile locally but could not persist the cache"
        );
    }
    Ok(version)
}

/// 一次完整刷新：必要时（并串行化后）访问发布源。
pub(crate) async fn refresh_once(
    spec: &CliClientProfileSpec,
    runtime: &RuntimeState,
) -> Result<String, ProfileRefreshError> {
    let fixed_version = fixed_version_override(spec);
    if fixed_version.is_some() || !refresh_enabled(spec) {
        return refresh_once_with_fetch(spec, runtime, fixed_version.as_deref(), false, || async {
            Err(ProfileRefreshError::InvalidMetadata)
        })
        .await;
    }
    let _ = restore_cached_profile(spec, runtime).await;
    let lock_key = format!("aether:client-profile:refresh:{}", spec.client);
    let owner = uuid::Uuid::now_v7().to_string();
    let Some(lease) = runtime
        .lock_try_acquire(&lock_key, &owner, Duration::from_secs(120))
        .await
        .map_err(|e| ProfileRefreshError::Cache(e.to_string()))?
    else {
        return Ok((spec.active_version)());
    };
    let result = async {
        // Concurrent startups must not all query the release source. A fresh,
        // verified cache is sufficient; per-node sync never accesses the network.
        if let Ok(Some(raw)) = runtime.kv_get(spec.cache_key).await {
            if let Ok(cached) = serde_json::from_str::<CachedProfile>(&raw) {
                let now = chrono::Utc::now().timestamp().max(0) as u64;
                if now >= cached.verified_at_unix_secs
                    && now - cached.verified_at_unix_secs < spec.refresh_interval.as_secs()
                    && version_sequence(&cached.version).is_ok_and(|cached_seq| {
                        version_sequence(&(spec.active_version)())
                            .is_ok_and(|active_seq| cached_seq >= active_seq)
                    })
                {
                    restore_cached_profile(spec, runtime).await?;
                    return Ok((spec.active_version)());
                }
            }
        }
        refresh_once_with_fetch(spec, runtime, None, true, || async {
            let client = build_release_client()?;
            fetch_latest_cli_version(spec, &client).await
        })
        .await
    }
    .await;
    let _ = runtime.lock_release(&lease).await;
    result
}

/// 启动阶段的一次性检查；失败只返回原因，调用方决定是否降级。
pub async fn prewarm(
    spec: &CliClientProfileSpec,
    runtime: &RuntimeState,
) -> Result<String, String> {
    refresh_once(spec, runtime)
        .await
        .map_err(|err| err.to_string())
}

/// 集群单例刷新的循环体。
///
/// 调用方负责把它挂到自己的 worker 监管器上（进程内唯一性、指标、实例 id）。
/// 启动阶段由 [`prewarm`] 完成一次检查；后台任务只负责后续定期刷新，
/// 因此先丢弃第一个 tick，避免重复建连。
pub async fn run_refresh_loop(spec: &'static CliClientProfileSpec, runtime: Arc<RuntimeState>) {
    let mut interval = tokio::time::interval(spec.refresh_interval);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    interval.tick().await;
    loop {
        interval.tick().await;
        match refresh_once(spec, &runtime).await {
            Ok(version) => info!(
                event_name = "cli_client_profile_refreshed",
                client = spec.client,
                version = %version,
                "refreshed CLI client profile"
            ),
            Err(error) => warn!(
                event_name = "cli_client_profile_refresh_failed",
                client = spec.client,
                error = %error,
                "keeping the previous CLI client profile after refresh failure"
            ),
        }
    }
}

/// One task per process (including frontdoor-only nodes), independent of the
/// cluster singleton release checkers. Dropping the guard aborts the task.
pub struct ClientProfileSyncGuard(JoinHandle<()>);

impl Drop for ClientProfileSyncGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// 每节点同步共享缓存：只读缓存，不访问发布源。
pub fn spawn_cache_sync(runtime: Arc<RuntimeState>) -> ClientProfileSyncGuard {
    ClientProfileSyncGuard(aether_runtime::task::spawn_named(
        "client-profile-cache-sync",
        async move {
            let mut interval = tokio::time::interval(PROFILE_SYNC_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                for spec in CLI_PROFILES {
                    let fixed = fixed_version_override(spec);
                    if let Err(error) = sync_cached_profile(spec, &runtime, fixed.as_deref()).await
                    {
                        warn!(event_name = "cli_client_profile_cache_sync_failed", client = spec.client, error = %error,
                        "keeping the previous local client profile");
                    }
                }
            }
        },
    ))
}
