//! 刷新、缓存与发布源请求的固定预算。
//!
//! 这些值不属于任何宿主，改动会影响所有节点共享同一份缓存画像的时间语义。

use std::time::Duration;

/// 已发布画像在共享缓存中的保留时间：一次官方验证可支撑一个月。
pub(crate) const PROFILE_CACHE_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// 同一客户端两次官方版本检查的最小间隔。
pub(crate) const PROFILE_REFRESH_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// 每节点从共享缓存同步画像的间隔（不访问网络）。
pub(crate) const PROFILE_SYNC_INTERVAL: Duration = Duration::from_secs(60);
/// 连接官方发布源的单次建连超时。
pub(crate) const RELEASE_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// 单次发布元数据请求的总超时。
pub(crate) const RELEASE_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// 发布元数据响应允许的最大字节数；超过即视为异常响应。
pub(crate) const MAX_RELEASE_BYTES: usize = 256 * 1024;
