//! 共享缓存中的画像：恢复、比较与发布。
//!
//! 缓存只是「已由别的节点验证过的版本」的旁路，任何缓存错误都不会阻断
//! 联网刷新。
//!
//! 「缓存不能把当前画像往回退」只在三条前提下成立：两边都能按 `version_sequence`
//! 解析出序号（解析不出是 `Err`，不是回退），且只有序号严格更大才发布。序号编码
//! 之所以单射，是因为 `version_sequence` 拒绝 pre-release、build 元数据与超过三位的
//! 段。`sync_cached_profile` 收到固定版本时不走这条比较：固定版本覆盖优先。

use aether_runtime_state::RuntimeState;
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::error::{version_sequence, ProfileRefreshError};
use crate::spec::CliClientProfileSpec;

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct CachedProfile {
    pub(crate) version: String,
    pub(crate) verified_at_unix_secs: u64,
}

pub(crate) fn publish(
    spec: &CliClientProfileSpec,
    version: &str,
) -> Result<(), ProfileRefreshError> {
    (spec.publish_version)(version).map_err(|_| ProfileRefreshError::InvalidMetadata)
}

pub(crate) fn cached_version_to_restore(
    cached: &CachedProfile,
    active_version: &str,
) -> Result<Option<String>, ProfileRefreshError> {
    let cached_sequence = version_sequence(&cached.version)?;
    let active_sequence = version_sequence(active_version)?;
    Ok((cached_sequence > active_sequence).then(|| cached.version.clone()))
}

pub(crate) async fn restore_cached_profile(
    spec: &CliClientProfileSpec,
    runtime: &RuntimeState,
) -> Result<(), ProfileRefreshError> {
    let Some(raw) = runtime
        .kv_get(spec.cache_key)
        .await
        .map_err(|err| ProfileRefreshError::Cache(err.to_string()))?
    else {
        return Ok(());
    };
    let cached = serde_json::from_str::<CachedProfile>(&raw)
        .map_err(|_| ProfileRefreshError::InvalidMetadata)?;
    if let Some(version) = cached_version_to_restore(&cached, &(spec.active_version)())? {
        publish(spec, &version)?;
        info!(
            event_name = "cli_client_profile_restored",
            client = spec.client,
            version = %version,
            verified_at_unix_secs = cached.verified_at_unix_secs,
            "restored cached CLI client profile"
        );
    }
    Ok(())
}

/// 把共享缓存里的版本应用到本节点；固定版本覆盖优先于缓存。
pub(crate) async fn sync_cached_profile(
    spec: &CliClientProfileSpec,
    runtime: &RuntimeState,
    fixed: Option<&str>,
) -> Result<(), ProfileRefreshError> {
    if let Some(version) = fixed {
        publish(spec, version)
    } else {
        restore_cached_profile(spec, runtime).await
    }
}
