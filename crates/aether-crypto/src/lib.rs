mod fernet_detect;
#[cfg(any(test, feature = "testkit"))]
mod python_fernet;
mod rsa_pkcs1_sha256;
mod secret;

/// Salt used by the retired Python gateway and by the current `aether-secret:v1`
/// root-key derivation. It is not secret material.
pub const APP_SALT_SEED: &[u8] = b"aether-v1";
/// Development-only key used by fixtures. Never valid in production.
pub const DEVELOPMENT_ENCRYPTION_KEY: &str = "dev-encryption-key-do-not-use-in-production";

pub use fernet_detect::looks_like_python_fernet_ciphertext;
#[cfg(any(test, feature = "testkit"))]
pub use python_fernet::{
    decrypt_python_fernet_ciphertext, derive_python_fernet_key, encrypt_python_fernet_plaintext,
    PythonFernetCompat, PythonFernetError,
};
pub use rsa_pkcs1_sha256::{rsa_pkcs1_sha256_sign, rsa_pkcs1_sha256_verify, RsaPkcs1Sha256Error};
pub use secret::{
    derive_root_key, derive_subkey, envelope_key_id, SecretContext, SecretEnvelopeError, SecretKey,
    SECRET_ENVELOPE_PREFIX,
};
