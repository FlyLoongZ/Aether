use std::borrow::Cow;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::io::Read;

use brotli::Decompressor as BrotliDecoder;
use flate2::read::{DeflateDecoder, GzDecoder};

pub enum ResponseBodyReadError {
    TooLarge { max_bytes: usize },
    Read(reqwest::Error),
}

// Avoid trusting a remote Content-Length as an allocation hint.  The stream
// remains allowed to grow up to the caller's actual body limit, but the first
// allocation stays modest when a peer advertises a very large response.
const MAX_INITIAL_RESPONSE_BODY_CAPACITY_BYTES: usize = 16 * 1024 * 1024;

impl fmt::Debug for ResponseBodyReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("ResponseBodyReadError");
        match self {
            Self::TooLarge { max_bytes } => {
                debug
                    .field("kind", &"too_large")
                    .field("max_bytes", max_bytes);
            }
            // Reqwest's Debug output may include the complete request URL,
            // including credentials embedded in a path or query. Keep the
            // underlying value available to explicit category helpers, but
            // never render it through this public error boundary.
            Self::Read(_) => {
                debug.field("kind", &"read");
            }
        }
        debug.finish()
    }
}

impl fmt::Display for ResponseBodyReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { max_bytes } => {
                write!(formatter, "response body exceeds {max_bytes} bytes")
            }
            Self::Read(_) => write!(formatter, "failed to read response body"),
        }
    }
}

impl Error for ResponseBodyReadError {
    // Do not expose the reqwest error chain to generic reporters. Callers that
    // need a retry/telemetry category can still pattern-match `Read(error)`
    // and inspect the concrete reqwest value deliberately.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        None
    }
}

/// Read a small control-plane response without trusting `Content-Length`.
///
/// The advertised length is rejected early when available, while the streamed
/// byte count remains authoritative for missing or dishonest length headers.
pub async fn read_response_bytes_with_limit(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, ResponseBodyReadError> {
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes as u64)
    {
        return Err(ResponseBodyReadError::TooLarge { max_bytes });
    }

    let initial_capacity = initial_response_body_capacity(response.content_length(), max_bytes);
    let mut body = Vec::with_capacity(initial_capacity);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(ResponseBodyReadError::Read)?
    {
        append_chunk_with_limit(&mut body, &chunk, max_bytes)?;
    }
    Ok(body)
}

/// [`decode_response_body_bytes_with_limit`] 的拒绝理由。
#[derive(Debug)]
pub enum ResponseContentDecodeError {
    /// 解码器拒绝了这段字节流；`message` 是解码器自身的诊断。
    Decode { encoding: String, message: String },
    /// 解压后的正文超过调用点给的限额。
    TooLarge { limit_bytes: usize },
}

impl fmt::Display for ResponseContentDecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decode { encoding, message } => {
                write!(
                    formatter,
                    "failed to decode {encoding} response body: {message}"
                )
            }
            Self::TooLarge { limit_bytes } => {
                write!(
                    formatter,
                    "decoded response body exceeds {limit_bytes} bytes"
                )
            }
        }
    }
}

impl Error for ResponseContentDecodeError {}

/// brotli 解码器的环形缓冲大小。
///
/// 沿用既有实现的值：它只影响解码过程中的内存占用与读块大小，不影响解码结果。
const BROTLI_DECODER_BUFFER_BYTES: usize = 4_096;

/// 按 `content-encoding` 解开一层正文编码，并拒绝膨胀超过 `limit_bytes` 的结果。
///
/// 限额必须落实在这里：解码器的输入由上游选择，只能先读 `limit_bytes + 1` 字节再判定，
/// 否则一个声明很小的压缩体可以解成任意大小。没有可识别的编码时零拷贝借用输入。
///
/// 不认识的编码（含 `zstd`）原样借用：本函数只撤销上游传输与运营侧验证两处共同处理过的
/// 那三种编码，其余编码由各自调用点决定如何看待。
pub fn decode_response_body_bytes_with_limit<'a>(
    headers: &BTreeMap<String, String>,
    body: &'a [u8],
    limit_bytes: usize,
) -> Result<Cow<'a, [u8]>, ResponseContentDecodeError> {
    let encoding = headers
        .get("content-encoding")
        .map(String::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_lowercase());
    match encoding.as_deref() {
        Some("gzip") => {
            let mut decoder = GzDecoder::new(body);
            read_decoder_with_limit("gzip", &mut decoder, limit_bytes).map(Cow::Owned)
        }
        Some("deflate") => {
            let mut decoder = DeflateDecoder::new(body);
            read_decoder_with_limit("deflate", &mut decoder, limit_bytes).map(Cow::Owned)
        }
        Some("br") => {
            let mut decoder = BrotliDecoder::new(body, BROTLI_DECODER_BUFFER_BYTES);
            read_decoder_with_limit("br", &mut decoder, limit_bytes).map(Cow::Owned)
        }
        _ => Ok(Cow::Borrowed(body)),
    }
}

fn read_decoder_with_limit(
    encoding: &str,
    decoder: &mut impl Read,
    limit_bytes: usize,
) -> Result<Vec<u8>, ResponseContentDecodeError> {
    let read_limit = u64::try_from(limit_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut limited = decoder.take(read_limit);
    let mut out = Vec::new();
    limited
        .read_to_end(&mut out)
        .map_err(|error| ResponseContentDecodeError::Decode {
            encoding: encoding.to_string(),
            message: error.to_string(),
        })?;
    if out.len() > limit_bytes {
        return Err(ResponseContentDecodeError::TooLarge { limit_bytes });
    }
    Ok(out)
}

fn initial_response_body_capacity(content_length: Option<u64>, max_bytes: usize) -> usize {
    content_length
        .and_then(|length| usize::try_from(length).ok())
        .unwrap_or(0)
        .min(max_bytes)
        .min(MAX_INITIAL_RESPONSE_BODY_CAPACITY_BYTES)
}

fn append_chunk_with_limit(
    body: &mut Vec<u8>,
    chunk: &[u8],
    max_bytes: usize,
) -> Result<(), ResponseBodyReadError> {
    let Some(next_len) = body.len().checked_add(chunk.len()) else {
        return Err(ResponseBodyReadError::TooLarge { max_bytes });
    };
    if next_len > max_bytes {
        return Err(ResponseBodyReadError::TooLarge { max_bytes });
    }
    body.extend_from_slice(chunk);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        append_chunk_with_limit, decode_response_body_bytes_with_limit,
        initial_response_body_capacity, ResponseBodyReadError, ResponseContentDecodeError,
    };
    use std::borrow::Cow;
    use std::collections::BTreeMap;
    use std::error::Error;
    use std::io::Write;

    use flate2::write::GzEncoder;
    use flate2::Compression;

    fn gzip(payload: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(payload)
            .expect("gzip encoder should accept the payload");
        encoder.finish().expect("gzip encoder should finish")
    }

    fn encoded_headers(content_encoding: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("content-encoding".to_string(), content_encoding.to_string())])
    }

    #[test]
    fn streamed_body_accepts_exact_limit() {
        let mut body = b"1234".to_vec();
        append_chunk_with_limit(&mut body, b"5678", 8).expect("exact limit should pass");
        assert_eq!(body, b"12345678");
    }

    #[test]
    fn streamed_body_rejects_limit_plus_one_without_appending_chunk() {
        let mut body = b"1234".to_vec();
        let error = append_chunk_with_limit(&mut body, b"56789", 8)
            .expect_err("limit plus one should fail");
        assert!(matches!(
            error,
            ResponseBodyReadError::TooLarge { max_bytes: 8 }
        ));
        assert_eq!(body, b"1234");
    }

    #[test]
    fn public_error_rendering_does_not_include_read_error_details() {
        let error = ResponseBodyReadError::TooLarge { max_bytes: 64 };
        assert_eq!(error.to_string(), "response body exceeds 64 bytes");
        assert!(error.source().is_none());
        assert!(format!("{error:?}").contains("too_large"));
    }

    #[test]
    fn gzip_response_body_is_decoded_within_the_limit() {
        let payload = b"the upstream chose to compress this".repeat(4);
        let compressed = gzip(&payload);
        let decoded = decode_response_body_bytes_with_limit(
            &encoded_headers(" gzip "),
            &compressed,
            payload.len(),
        )
        .expect("an encoded body within the limit should decode");
        assert_eq!(&*decoded, payload.as_slice());
        assert!(
            matches!(decoded, Cow::Owned(_)),
            "a decoded body cannot borrow the compressed input"
        );
    }

    #[test]
    fn a_decoded_body_over_the_limit_is_rejected() {
        let payload = b"the upstream chose to expand this".repeat(4);
        let error =
            decode_response_body_bytes_with_limit(&encoded_headers("gzip"), &gzip(&payload), 8)
                .expect_err("a body that inflates past the limit should be rejected");
        assert!(matches!(
            error,
            ResponseContentDecodeError::TooLarge { limit_bytes: 8 }
        ));
    }

    #[test]
    fn an_undecoded_body_is_borrowed_not_copied() {
        for headers in [BTreeMap::new(), encoded_headers("zstd")] {
            let body = b"plain upstream bytes".to_vec();
            let decoded = decode_response_body_bytes_with_limit(&headers, &body, 64)
                .expect("a body without a handled encoding should pass through");
            match decoded {
                Cow::Borrowed(bytes) => assert_eq!(bytes.as_ptr(), body.as_ptr()),
                Cow::Owned(_) => panic!("no handled content-encoding must borrow the input"),
            }
        }
    }

    #[test]
    fn an_undecodable_body_reports_the_encoding_and_the_decoder_message() {
        let error =
            decode_response_body_bytes_with_limit(&encoded_headers("gzip"), b"not gzip", 64)
                .expect_err("a non-gzip body claiming gzip should be rejected");
        match error {
            ResponseContentDecodeError::Decode { encoding, message } => {
                assert_eq!(encoding, "gzip");
                assert!(!message.is_empty(), "the decoder diagnosis is kept");
            }
            ResponseContentDecodeError::TooLarge { .. } => panic!("expected a decode failure"),
        }
    }

    #[test]
    fn initial_capacity_does_not_trust_giant_content_length() {
        assert_eq!(
            initial_response_body_capacity(Some(u64::MAX), usize::MAX),
            16 * 1024 * 1024
        );
        assert_eq!(initial_response_body_capacity(Some(1024), usize::MAX), 1024);
        assert_eq!(initial_response_body_capacity(None, usize::MAX), 0);
    }
}
