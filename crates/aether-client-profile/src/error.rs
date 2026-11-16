//! 刷新失败原因与版本序比较。

use semver::Version;

use crate::consts::MAX_RELEASE_BYTES;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ProfileRefreshError {
    #[error("CLI release client initialization failed: {0}")]
    Client(#[from] reqwest::Error),
    #[error("CLI release request returned HTTP {0}")]
    HttpStatus(u16),
    #[error("CLI release response exceeded {MAX_RELEASE_BYTES} bytes")]
    ResponseTooLarge,
    #[error("CLI release metadata is invalid")]
    InvalidMetadata,
    #[error("CLI release version is older than the active profile")]
    Rollback,
    #[error("CLI profile cache operation failed: {0}")]
    Cache(String),
    #[error("stable channel failed ({stable}); npm fallback failed ({npm})")]
    AllSourcesFailed { stable: String, npm: String },
}

/// 把 `major.minor.patch` 折叠成单调可比较的序数。
///
/// 预发布与构建元数据一律拒绝：客户端画像只跟随正式发布，否则同一
/// `latest` 标签会在不同节点上解析出不可比较的版本。
pub(crate) fn version_sequence(version: &str) -> Result<u64, ProfileRefreshError> {
    let parsed = Version::parse(version).map_err(|_| ProfileRefreshError::InvalidMetadata)?;
    if !parsed.pre.is_empty()
        || !parsed.build.is_empty()
        || parsed.major > 999
        || parsed.minor > 999
        || parsed.patch > 999
    {
        return Err(ProfileRefreshError::InvalidMetadata);
    }
    Ok(1 + parsed.major * 1_000_000 + parsed.minor * 1_000 + parsed.patch)
}
