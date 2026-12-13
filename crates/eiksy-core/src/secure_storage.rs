//! Read-only-compatible codec for the legacy Go secure-storage v1 format.
//!
//! This module deliberately does not open SQLite or the OS keyring. It only
//! implements the byte-for-byte cryptographic envelope so compatibility can
//! be established before credential migration is introduced.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const FORMAT_VERSION: u32 = 1;
const MASTER_KEY_SIZE: usize = 32;
const SALT_SIZE: usize = 16;
const NONCE_SIZE: usize = 24;
const ARGON2_MEMORY_KIB: u32 = 64 * 1024;
const ARGON2_ITERATIONS: u32 = 3;
const ARGON2_LANES: u32 = 4;
const AEAD_TAG_SIZE: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecureStoreError {
    InvalidRecord(String),
    UnsupportedVersion(u32),
    InvalidMasterPassword,
    InvalidKeyLength,
    Crypto(String),
}

impl std::fmt::Display for SecureStoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRecord(message) => {
                write!(formatter, "invalid secure-store record: {message}")
            }
            Self::UnsupportedVersion(version) => {
                write!(
                    formatter,
                    "secure-store format version {version} is not supported"
                )
            }
            Self::InvalidMasterPassword => write!(formatter, "invalid master password"),
            Self::InvalidKeyLength => write!(formatter, "master key must be exactly 32 bytes"),
            Self::Crypto(message) => {
                write!(
                    formatter,
                    "secure-store cryptographic operation failed: {message}"
                )
            }
        }
    }
}

impl std::error::Error for SecureStoreError {}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WrappedMasterKeyRecord {
    version: u32,
    salt: String,
    nonce: String,
    ciphertext: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EncryptedSecretRecord {
    version: u32,
    nonce: String,
    ciphertext: String,
}

/// Derive the legacy Go master-key wrapping key using Argon2id v1.3.
pub fn derive_legacy_wrapping_key(
    password: &str,
    salt: &[u8],
) -> Result<Zeroizing<Vec<u8>>, SecureStoreError> {
    if salt.len() != SALT_SIZE {
        return Err(SecureStoreError::InvalidRecord(
            "master-key salt must be exactly 16 bytes".into(),
        ));
    }
    let params = Params::new(
        ARGON2_MEMORY_KIB,
        ARGON2_ITERATIONS,
        ARGON2_LANES,
        Some(MASTER_KEY_SIZE),
    )
    .map_err(|error| SecureStoreError::Crypto(error.to_string()))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new(vec![0_u8; MASTER_KEY_SIZE]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|error| SecureStoreError::Crypto(error.to_string()))?;
    Ok(key)
}

/// Decode a Go-compatible wrapped master-key JSON record.
pub fn unwrap_legacy_master_key(
    password: &str,
    payload: &str,
) -> Result<Zeroizing<Vec<u8>>, SecureStoreError> {
    let record: WrappedMasterKeyRecord = serde_json::from_str(payload)
        .map_err(|error| SecureStoreError::InvalidRecord(error.to_string()))?;
    if record.version != FORMAT_VERSION {
        return Err(SecureStoreError::UnsupportedVersion(record.version));
    }

    let salt = decode_field(&record.salt, "salt")?;
    let nonce = decode_field(&record.nonce, "nonce")?;
    let ciphertext = decode_field(&record.ciphertext, "ciphertext")?;
    if salt.len() != SALT_SIZE {
        return Err(SecureStoreError::InvalidRecord(
            "master-key salt must be exactly 16 bytes".into(),
        ));
    }
    if nonce.len() != NONCE_SIZE {
        return Err(SecureStoreError::InvalidRecord(
            "XChaCha20 nonce must be exactly 24 bytes".into(),
        ));
    }
    if ciphertext.len() != MASTER_KEY_SIZE + AEAD_TAG_SIZE {
        return Err(SecureStoreError::InvalidRecord(
            "wrapped master-key ciphertext must be exactly 48 bytes".into(),
        ));
    }

    let wrapping_key = derive_legacy_wrapping_key(password, &salt)?;
    let plaintext = decrypt_aead(&wrapping_key, &nonce, &ciphertext)
        .map_err(|_| SecureStoreError::InvalidMasterPassword)?;
    if plaintext.len() != MASTER_KEY_SIZE {
        return Err(SecureStoreError::InvalidRecord(
            "unwrapped master key must be exactly 32 bytes".into(),
        ));
    }
    Ok(Zeroizing::new(plaintext))
}

/// Decrypt one legacy Go secrets.value JSON envelope.
pub fn decrypt_legacy_secret(
    master_key: &[u8],
    payload: &str,
) -> Result<Zeroizing<Vec<u8>>, SecureStoreError> {
    validate_master_key(master_key)?;
    let record: EncryptedSecretRecord = serde_json::from_str(payload)
        .map_err(|error| SecureStoreError::InvalidRecord(error.to_string()))?;
    if record.version != FORMAT_VERSION {
        return Err(SecureStoreError::UnsupportedVersion(record.version));
    }

    let nonce = decode_field(&record.nonce, "nonce")?;
    let ciphertext = decode_field(&record.ciphertext, "ciphertext")?;
    if nonce.len() != NONCE_SIZE {
        return Err(SecureStoreError::InvalidRecord(
            "XChaCha20 nonce must be exactly 24 bytes".into(),
        ));
    }
    if ciphertext.len() < AEAD_TAG_SIZE {
        return Err(SecureStoreError::InvalidRecord(
            "encrypted secret is shorter than the authentication tag".into(),
        ));
    }
    let plaintext = decrypt_aead(master_key, &nonce, &ciphertext)
        .map_err(|error| SecureStoreError::Crypto(error.to_string()))?;
    Ok(Zeroizing::new(plaintext))
}

/// Encrypt a secret using the legacy Go v1 JSON envelope.
pub fn encrypt_legacy_secret(
    master_key: &[u8],
    plaintext: &[u8],
) -> Result<String, SecureStoreError> {
    validate_master_key(master_key)?;
    let mut nonce = [0_u8; NONCE_SIZE];
    OsRng.fill_bytes(&mut nonce);
    let ciphertext = encrypt_aead(master_key, &nonce, plaintext)?;
    serde_json::to_string(&EncryptedSecretRecord {
        version: FORMAT_VERSION,
        nonce: STANDARD.encode(nonce),
        ciphertext: STANDARD.encode(ciphertext),
    })
    .map_err(|error| SecureStoreError::Crypto(error.to_string()))
}

/// Wrap a 32-byte master key in the legacy Go v1 keyring JSON envelope.
pub fn wrap_legacy_master_key(
    password: &str,
    master_key: &[u8],
) -> Result<String, SecureStoreError> {
    validate_master_key(master_key)?;
    let mut salt = [0_u8; SALT_SIZE];
    let mut nonce = [0_u8; NONCE_SIZE];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce);
    let wrapping_key = derive_legacy_wrapping_key(password, &salt)?;
    let ciphertext = encrypt_aead(&wrapping_key, &nonce, master_key)?;
    serde_json::to_string(&WrappedMasterKeyRecord {
        version: FORMAT_VERSION,
        salt: STANDARD.encode(salt),
        nonce: STANDARD.encode(nonce),
        ciphertext: STANDARD.encode(ciphertext),
    })
    .map_err(|error| SecureStoreError::Crypto(error.to_string()))
}

fn validate_master_key(master_key: &[u8]) -> Result<(), SecureStoreError> {
    if master_key.len() != MASTER_KEY_SIZE {
        return Err(SecureStoreError::InvalidKeyLength);
    }
    Ok(())
}

fn decode_field(value: &str, field: &str) -> Result<Vec<u8>, SecureStoreError> {
    STANDARD.decode(value).map_err(|error| {
        SecureStoreError::InvalidRecord(format!("invalid base64 {field}: {error}"))
    })
}

fn encrypt_aead(key: &[u8], nonce: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, SecureStoreError> {
    let cipher = XChaCha20Poly1305::new_from_slice(key)
        .map_err(|error| SecureStoreError::Crypto(error.to_string()))?;
    cipher
        .encrypt(XNonce::from_slice(nonce), plaintext)
        .map_err(|error| SecureStoreError::Crypto(error.to_string()))
}

fn decrypt_aead(key: &[u8], nonce: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>, SecureStoreError> {
    let cipher = XChaCha20Poly1305::new_from_slice(key)
        .map_err(|error| SecureStoreError::Crypto(error.to_string()))?;
    cipher
        .decrypt(XNonce::from_slice(nonce), ciphertext)
        .map_err(|error| SecureStoreError::Crypto(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_golden_records_generated_by_the_legacy_go_codec() {
        const WRAPPED: &str = r#"{"version":1,"salt":"AAECAwQFBgcICQoLDA0ODw==","nonce":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYX","ciphertext":"SPUvNjl/DKuESqC0dfOeIQda0JLoATgsS8Z3ErgQbQf6Hlh8nXfGLSPWJX0DklK6"}"#;
        const SECRET: &str = r#"{"version":1,"nonce":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYX","ciphertext":"R7flEFGb73GA9XgwjD3tY5VWsPSmLWtZDu2ZyjHghsMGmRYZmA=="}"#;

        let master_key = unwrap_legacy_master_key("test-master-password", WRAPPED).unwrap();
        assert_eq!(&*master_key, &[0x5a_u8; MASTER_KEY_SIZE]);

        let plaintext = decrypt_legacy_secret(&master_key, SECRET).unwrap();
        assert_eq!(&*plaintext, b"legacy-secret-fixture");
    }

    #[test]
    fn argon2id_parameters_match_the_legacy_go_implementation() {
        let salt: Vec<u8> = (0..SALT_SIZE as u8).collect();
        let key = derive_legacy_wrapping_key("test-master-password", &salt).unwrap();
        assert_eq!(
            key.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "585fa18b785b2d29000acfac53d69a56fa5b71ab7f10d31aa38a70b6a2f62405"
        );
    }

    #[test]
    fn wrapped_master_key_round_trips() {
        let master_key = [0x5a_u8; MASTER_KEY_SIZE];
        let payload = wrap_legacy_master_key("test-master-password", &master_key).unwrap();
        let unwrapped = unwrap_legacy_master_key("test-master-password", &payload).unwrap();
        assert_eq!(&*unwrapped, &master_key);
    }

    #[test]
    fn wrong_password_is_reported_without_exposing_crypto_details() {
        let master_key = [0x31_u8; MASTER_KEY_SIZE];
        let payload = wrap_legacy_master_key("correct-password", &master_key).unwrap();
        let error = unwrap_legacy_master_key("wrong-password", &payload).unwrap_err();
        assert_eq!(error, SecureStoreError::InvalidMasterPassword);
        assert_eq!(error.to_string(), "invalid master password");
    }

    #[test]
    fn encrypted_secret_round_trips_binary_data() {
        let master_key = [0x77_u8; MASTER_KEY_SIZE];
        let secret = b"token\0with-binary-data\xff";
        let payload = encrypt_legacy_secret(&master_key, secret).unwrap();
        let decrypted = decrypt_legacy_secret(&master_key, &payload).unwrap();
        assert_eq!(&*decrypted, secret);
    }

    #[test]
    fn rejects_unknown_wrapped_key_version() {
        let payload = r#"{"version":2,"salt":"","nonce":"","ciphertext":""}"#;
        assert_eq!(
            unwrap_legacy_master_key("password", payload).unwrap_err(),
            SecureStoreError::UnsupportedVersion(2)
        );
    }

    #[test]
    fn rejects_unknown_secret_version() {
        let payload = r#"{"version":2,"nonce":"","ciphertext":""}"#;
        assert_eq!(
            decrypt_legacy_secret(&[0_u8; MASTER_KEY_SIZE], payload).unwrap_err(),
            SecureStoreError::UnsupportedVersion(2)
        );
    }

    #[test]
    fn rejects_wrong_nonce_and_salt_lengths() {
        let wrapped = r#"{"version":1,"salt":"AA==","nonce":"AA==","ciphertext":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#;
        assert!(matches!(
            unwrap_legacy_master_key("password", wrapped),
            Err(SecureStoreError::InvalidRecord(_))
        ));

        let secret = r#"{"version":1,"nonce":"AA==","ciphertext":"AAAAAAAAAAAAAAAAAAAAAA=="}"#;
        assert!(matches!(
            decrypt_legacy_secret(&[0_u8; MASTER_KEY_SIZE], secret),
            Err(SecureStoreError::InvalidRecord(_))
        ));
    }

    #[test]
    fn rejects_tampered_secret_ciphertext() {
        let master_key = [0x19_u8; MASTER_KEY_SIZE];
        let payload = encrypt_legacy_secret(&master_key, b"secret").unwrap();
        let mut record: EncryptedSecretRecord = serde_json::from_str(&payload).unwrap();
        let mut ciphertext = STANDARD.decode(record.ciphertext).unwrap();
        ciphertext[0] ^= 0x80;
        record.ciphertext = STANDARD.encode(ciphertext);
        let tampered = serde_json::to_string(&record).unwrap();

        assert!(decrypt_legacy_secret(&master_key, &tampered).is_err());
    }

    #[test]
    fn rejects_invalid_master_key_size() {
        assert_eq!(
            encrypt_legacy_secret(&[0_u8; 31], b"secret").unwrap_err(),
            SecureStoreError::InvalidKeyLength
        );
    }
}
