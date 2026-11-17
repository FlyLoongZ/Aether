//! 进程级 rustls 加密 provider 的安装。
//!
//! provider 是进程全局的，且 `install_default` 在已有 provider 时会返回错误，因此这里丢弃
//! 该错误：谁先跑到，谁就决定了最终 provider。`Once` 只省掉重复的安装尝试，幂等性来自
//! `install_default` 自身，调用方不需要关心自己是不是第一个。

use std::sync::Once;

/// 安装 aws-lc-rs 版 rustls 加密 provider，每个进程只实际安装一次。
pub fn ensure_rustls_crypto_provider() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

#[cfg(test)]
mod tests {
    use super::ensure_rustls_crypto_provider;

    /// 只断言可重复调用：provider 是进程全局的，别的测试或启动路径可能已经先装好，
    /// 因此这里无法断言「本次调用赢了」。
    #[test]
    fn installing_the_crypto_provider_twice_is_a_no_op() {
        ensure_rustls_crypto_provider();
        ensure_rustls_crypto_provider();
    }
}
