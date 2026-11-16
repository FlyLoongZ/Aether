//! 官方发布源的抓取与严格校验。
//!
//! 校验以「整包一致」为单位：主包版本与全部平台包版本必须来自同一份发布，
//! 任何一项缺失或版本错位都视为未完成的发布并整体拒绝。

use std::collections::BTreeMap;
use std::future::Future;

use futures_util::StreamExt as _;
use reqwest::{redirect::Policy, Client};
use serde::Deserialize;

use crate::consts::{MAX_RELEASE_BYTES, RELEASE_CONNECT_TIMEOUT, RELEASE_REQUEST_TIMEOUT};
use crate::error::{version_sequence, ProfileRefreshError};
use crate::spec::CliClientProfileSpec;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NpmRelease {
    name: String,
    version: String,
    #[serde(default)]
    optional_dependencies: BTreeMap<String, String>,
}

/// 校验官方 npm 标签及全部平台依赖来自同一版本发布。
pub(crate) fn parse_cli_release(
    spec: &CliClientProfileSpec,
    bytes: &[u8],
) -> Result<String, ProfileRefreshError> {
    if bytes.len() > MAX_RELEASE_BYTES {
        return Err(ProfileRefreshError::ResponseTooLarge);
    }
    let release = serde_json::from_slice::<NpmRelease>(bytes)
        .map_err(|_| ProfileRefreshError::InvalidMetadata)?;
    let sequence = version_sequence(&release.version)?;
    if sequence == 0
        || release.name != spec.package_name
        || spec.platform_targets.iter().any(|target| {
            let (name, expected) =
                (spec.platform_dependency)(spec.package_name, target, &release.version);
            release.optional_dependencies.get(&name) != Some(&expected)
        })
    {
        return Err(ProfileRefreshError::InvalidMetadata);
    }
    Ok(release.version)
}

pub(crate) fn build_release_client() -> Result<Client, ProfileRefreshError> {
    Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(RELEASE_CONNECT_TIMEOUT)
        .timeout(RELEASE_REQUEST_TIMEOUT)
        .build()
        .map_err(ProfileRefreshError::Client)
}

pub(crate) async fn fetch_bounded(
    client: &Client,
    url: &str,
) -> Result<Vec<u8>, ProfileRefreshError> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(ProfileRefreshError::Client)?;
    if !response.status().is_success() {
        return Err(ProfileRefreshError::HttpStatus(response.status().as_u16()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RELEASE_BYTES as u64)
    {
        return Err(ProfileRefreshError::ResponseTooLarge);
    }

    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(ProfileRefreshError::Client)?;
        if bytes.len().saturating_add(chunk.len()) > MAX_RELEASE_BYTES {
            return Err(ProfileRefreshError::ResponseTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// stable 通道返回裸版本号文本，不允许 HTML 或预发布标记。
pub(crate) fn parse_stable_channel(bytes: &[u8]) -> Result<String, ProfileRefreshError> {
    if bytes.len() > MAX_RELEASE_BYTES {
        return Err(ProfileRefreshError::ResponseTooLarge);
    }
    let version = std::str::from_utf8(bytes)
        .map_err(|_| ProfileRefreshError::InvalidMetadata)?
        .trim();
    version_sequence(version)?;
    Ok(version.to_owned())
}

pub(crate) async fn fetch_latest_with_fallback<S, SF, N, NF>(
    stable: S,
    npm: N,
) -> Result<String, ProfileRefreshError>
where
    S: FnOnce() -> SF,
    SF: Future<Output = Result<String, ProfileRefreshError>>,
    N: FnOnce() -> NF,
    NF: Future<Output = Result<String, ProfileRefreshError>>,
{
    match stable().await {
        Ok(version) => Ok(version),
        Err(stable) => npm()
            .await
            .map_err(|npm| ProfileRefreshError::AllSourcesFailed {
                stable: stable.to_string(),
                npm: npm.to_string(),
            }),
    }
}

pub(crate) async fn fetch_latest_cli_version(
    spec: &CliClientProfileSpec,
    client: &Client,
) -> Result<String, ProfileRefreshError> {
    let npm =
        || async { parse_cli_release(spec, &fetch_bounded(client, spec.release_endpoint).await?) };
    if let Some(url) = spec.stable_channel {
        fetch_latest_with_fallback(
            || async { parse_stable_channel(&fetch_bounded(client, url).await?) },
            npm,
        )
        .await
    } else {
        npm().await
    }
}
