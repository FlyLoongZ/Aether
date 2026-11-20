//! Shape detection for retired Python-Fernet ciphertext.
//!
//! The compatibility reader is gone, but stored values still need to be
//! classified as legacy so operators get a clear error instead of an
//! "unrecognized plaintext" result. Detection is deliberately allocation-bounded
//! and never attempts authentication.

use base64::decoded_len_estimate;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;

const FERNET_VERSION: u8 = 0x80;
const HMAC_SIZE: usize = 32;
const IV_SIZE: usize = 16;
const MIN_CIPHERTEXT_SIZE: usize = 16;
const MIN_TOKEN_SIZE: usize = 1 + 8 + IV_SIZE + MIN_CIPHERTEXT_SIZE + HMAC_SIZE;
const STANDARD_FERNET_TOKEN_PREFIX: &str = "gAAAA";
const WRAPPED_FERNET_TOKEN_PREFIX: &str = "Z0FBQUFB";
const MAX_FERNET_PLAINTEXT_BYTES: usize = 16 * 1024 * 1024;
const AES_BLOCK_SIZE: usize = 16;
const MAX_FERNET_TOKEN_BYTES: usize =
    1 + 8 + IV_SIZE + MAX_FERNET_PLAINTEXT_BYTES + AES_BLOCK_SIZE + HMAC_SIZE;

enum BoundedBase64Error {
    TooLarge,
    Invalid,
}

fn maximum_base64_len_for_decoded_limit(decoded_limit: usize) -> usize {
    decoded_limit
        .checked_add(2)
        .and_then(|value| value.checked_div(3))
        .and_then(|value| value.checked_mul(4))
        .unwrap_or(usize::MAX)
}

fn decode_urlsafe_with_limit(
    value: &str,
    decoded_limit: usize,
) -> Result<Vec<u8>, BoundedBase64Error> {
    decode_urlsafe_bytes_with_limit(value.as_bytes(), decoded_limit)
}

fn decode_urlsafe_bytes_with_limit(
    value: &[u8],
    decoded_limit: usize,
) -> Result<Vec<u8>, BoundedBase64Error> {
    if value.len() > maximum_base64_len_for_decoded_limit(decoded_limit) {
        return Err(BoundedBase64Error::TooLarge);
    }
    let mut decoded = Vec::with_capacity(decoded_len_estimate(value.len()));
    match URL_SAFE.decode_vec(value, &mut decoded) {
        Ok(()) if decoded.len() <= decoded_limit => Ok(decoded),
        Ok(()) => Err(BoundedBase64Error::TooLarge),
        Err(_) => {
            decoded.clear();
            URL_SAFE_NO_PAD
                .decode_vec(value, &mut decoded)
                .map_err(|_| BoundedBase64Error::Invalid)?;
            if decoded.len() > decoded_limit {
                return Err(BoundedBase64Error::TooLarge);
            }
            Ok(decoded)
        }
    }
}

fn minimum_wrapped_token_len() -> usize {
    maximum_base64_len_for_decoded_limit(maximum_base64_len_for_decoded_limit(MIN_TOKEN_SIZE))
}

fn base64_unpadded_len(input_len: usize) -> usize {
    let full_chunks = (input_len / 3) * 4;
    match input_len % 3 {
        0 => full_chunks,
        1 => full_chunks + 2,
        _ => full_chunks + 3,
    }
}

/// Returns true when `ciphertext` has the shape of a Python-Fernet token.
pub fn looks_like_python_fernet_ciphertext(ciphertext: &str) -> bool {
    let ciphertext = ciphertext.trim();
    if ciphertext.is_empty() {
        return false;
    }
    let max_inner_encoded_bytes = maximum_base64_len_for_decoded_limit(MAX_FERNET_TOKEN_BYTES);
    if ciphertext.len() > maximum_base64_len_for_decoded_limit(max_inner_encoded_bytes) {
        return false;
    }
    if (ciphertext.len() >= minimum_wrapped_token_len()
        && ciphertext.starts_with(WRAPPED_FERNET_TOKEN_PREFIX))
        || (ciphertext.len() >= base64_unpadded_len(MIN_TOKEN_SIZE)
            && ciphertext.starts_with(STANDARD_FERNET_TOKEN_PREFIX))
    {
        return true;
    }
    if ciphertext.len() < minimum_wrapped_token_len() {
        return false;
    }

    let Ok(outer) = decode_urlsafe_with_limit(ciphertext, max_inner_encoded_bytes) else {
        return false;
    };
    let Ok(inner) = decode_urlsafe_bytes_with_limit(&outer, MAX_FERNET_TOKEN_BYTES) else {
        return false;
    };

    inner.len() >= MIN_TOKEN_SIZE && inner.first().copied() == Some(FERNET_VERSION)
}
