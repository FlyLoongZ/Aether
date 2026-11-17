//! 需要真实端口的测试统一从这里取 loopback 监听器。
//!
//! 监听器本身只做绑定，接线仍由调用方完成：这里的价值是把「临时端口偶发绑定
//! 失败」这件事收在一次重试里，而不是让每个测试各写一遍。

use std::io;
use std::time::Duration;

/// 绑定重试次数：并发起停的测试套件会短暂耗尽临时端口区间，单次绑定不够稳。
const LOOPBACK_BIND_MAX_ATTEMPTS: usize = 120;
/// 相邻两次绑定尝试的间隔；与上面的次数共同把重试预算封在 6 秒内。
const LOOPBACK_BIND_RETRY_DELAY: Duration = Duration::from_millis(50);

/// 在 `127.0.0.1:0` 上绑定一个临时端口。
///
/// 只有端口层面的瞬时失败会重试，其余错误立即返回。
pub async fn bind_loopback_listener() -> io::Result<tokio::net::TcpListener> {
    let mut last_retryable_error = None;

    for attempt in 1..=LOOPBACK_BIND_MAX_ATTEMPTS {
        match tokio::net::TcpListener::bind("127.0.0.1:0").await {
            Ok(listener) => return Ok(listener),
            // 最后一轮必然走下面的分支，所以本分支的重试次数总有上界。
            Err(err)
                if attempt < LOOPBACK_BIND_MAX_ATTEMPTS
                    && is_retryable_loopback_bind_error(&err) =>
            {
                last_retryable_error = Some(err);
                tokio::time::sleep(LOOPBACK_BIND_RETRY_DELAY).await;
            }
            Err(err) => return Err(err),
        }
    }

    // 循环体每条路径都提前返回，这里只是给类型检查一个出口。
    let err =
        last_retryable_error.expect("loopback bind retries should record the last retryable error");
    Err(io::Error::new(
        err.kind(),
        format!("loopback bind failed after {LOOPBACK_BIND_MAX_ATTEMPTS} attempts: {err}"),
    ))
}

/// 只认端口被短暂占用或不可用的三类错误；其余失败重试满 6 秒也不会有别的结果。
fn is_retryable_loopback_bind_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::PermissionDenied
            | io::ErrorKind::AddrInUse
            | io::ErrorKind::AddrNotAvailable
    )
}

#[cfg(test)]
mod tests {
    use super::bind_loopback_listener;

    #[tokio::test]
    async fn consecutive_binds_take_distinct_loopback_ports() {
        // 两个监听器必须同时持有：先丢掉第一个，端口可能被第二次绑到同一个上。
        let first = bind_loopback_listener().await.expect("首次绑定应成功");
        let second = bind_loopback_listener().await.expect("第二次绑定应成功");

        let first_addr = first.local_addr().expect("首个监听器应已绑定");
        let second_addr = second.local_addr().expect("第二个监听器应已绑定");

        assert!(
            first_addr.ip().is_loopback(),
            "首个监听器应落在 loopback 上"
        );
        assert!(
            second_addr.ip().is_loopback(),
            "第二个监听器应落在 loopback 上"
        );
        assert_ne!(
            first_addr.port(),
            second_addr.port(),
            "两次绑定应分到不同端口"
        );
    }
}
