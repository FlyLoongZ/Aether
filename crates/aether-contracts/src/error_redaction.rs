//! Credential scrubbing for error text that reaches logs.
//!
//! Free-text rules only: a value whose key is not in the list above, or whose
//! field name is encoded, will not be recognised. Used by five crates that
//! cannot reach the gateway's error type, which is why it lives below all of
//! them rather than next to `GatewayError`.

use std::sync::LazyLock;

use regex::Regex;

// 按 URL authority 的边界匹配 userinfo，避免跨过路径、查询串和片段中的 @。
static ERROR_URL_USERINFO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)([a-z][a-z0-9+.-]*://)[^\s/?\#"<>]*@"#)
        .expect("error URL userinfo regex should compile")
});

static ERROR_CREDENTIAL_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix)
        \b
            (?:password|passwd|pwd|(?:access|refresh|id|session|auth)[_-]?token|token|
               (?:client[_-]?)?secret|(?:api|access|secret|private)[_-]?key|
               (?:proxy[_-])?authorization)
            (?:\\*["'])?(?:\s|\\+[nrt])*[:=](?:\s|\\+[nrt])*
            (?:Some\((?:\s|\\+[nrt])*)?
            (?:(?:Bearer|Basic)(?:\s|\\+[nrt])+)?
        |(?:\b|\\+[nrt])Bearer(?:\s|\\+[nrt])+"#,
    )
    .expect("error credential prefix regex should compile")
});

/// 日志摘要：移除 URL userinfo、常见凭据键值和 Bearer 内容，再限制为 256 字节。
/// 这是自由文本的有限规则，不能保证识别任意敏感内容或编码后的字段名。
pub fn redact_error_detail(error: &impl std::fmt::Display) -> String {
    redact_error_str(&error.to_string())
}

/// 脱敏 Debug 格式的错误详情（用于未实现 Display 的错误类型）。
pub fn redact_error_debug(error: &impl std::fmt::Debug) -> String {
    redact_error_str(&format!("{error:?}"))
}

pub fn redact_error_str(message: &str) -> String {
    const MAX_LEN: usize = 256;
    // 必须先处理完整凭据，再截断；否则截断位置可能落在密码和 @host 之间。
    let mut redacted = redact_error_str_unbounded(message);
    if redacted.len() > MAX_LEN {
        let mut end = MAX_LEN;
        while !redacted.is_char_boundary(end) {
            end -= 1;
        }
        redacted.truncate(end);
        redacted.push_str("...");
    }
    redacted
}

/// 详情日志仅取消长度限制，继续使用与摘要相同的凭据脱敏规则。
pub fn redact_error_str_unbounded(message: &str) -> String {
    let urls_redacted = ERROR_URL_USERINFO.replace_all(message, "$1");
    let mut result = String::with_capacity(urls_redacted.len());
    let mut cursor = 0;
    let mut prefixes = ERROR_CREDENTIAL_PREFIX.find_iter(&urls_redacted).peekable();
    while let Some(prefix) = prefixes.next() {
        // 带引号的值可能包含 password= 等文本，已遮盖的内容不再重复处理。
        if prefix.start() < cursor {
            continue;
        }
        let value_start = prefix.end();
        // 未引用的值最多读到下一个凭据字段，避免吞掉它的开头却留下带空格的值。
        let unquoted_limit = prefixes
            .peek()
            .map_or(urls_redacted.len() - value_start, |next| {
                urls_redacted[value_start..next.start()]
                    .trim_end_matches([',', ';', '&'])
                    .len()
            });
        let value_end =
            value_start + credential_value_len(&urls_redacted[value_start..], unquoted_limit);
        result.push_str(&urls_redacted[cursor..value_start]);
        result.push_str("[REDACTED]");
        cursor = value_end;
    }
    result.push_str(&urls_redacted[cursor..]);
    result
}

fn credential_value_len(value: &str, unquoted_limit: usize) -> usize {
    let bytes = value.as_bytes();
    let opening_slashes = bytes.iter().take_while(|byte| **byte == b'\\').count();
    if let Some(quote @ (b'"' | b'\'')) = bytes.get(opening_slashes) {
        // 仅同一转义层的引号可闭合；无法确认边界时多遮盖，避免泄露密码尾部。
        let mut slashes = 0;
        for (index, byte) in bytes.iter().enumerate().skip(opening_slashes + 1) {
            if byte == quote && slashes == opening_slashes {
                return index + 1;
            }
            slashes = if *byte == b'\\' { slashes + 1 } else { 0 };
        }
        // 不完整的引号内容整体遮盖，避免保留密码片段。
        return value.len();
    }

    let mut escaped = false;
    // DSN 未引用密码中的标点也可能是凭据，只以未转义的空白为结束边界。
    for (index, ch) in value[..unquoted_limit].char_indices() {
        if ch == '\\' {
            escaped = true;
        } else if escaped {
            escaped = false;
        } else if ch.is_whitespace() {
            return index;
        }
    }
    unquoted_limit
}
