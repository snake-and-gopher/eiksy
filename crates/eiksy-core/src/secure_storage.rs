//! Rust-native encrypted secret storage. No plaintext fallback or legacy format support.

use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use rand::{rngs::OsRng, RngCore};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::Builder;
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 8] = b"EIKSYSEC";
const VERSION: u8 = 1;
const NONCE_LEN: usize = 24;
const HEADER_LEN: usize = 33;
const MAX_STORE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SECRET_BYTES: usize = 1024 * 1024;
const KEY_LEN: usize = 32;
const AAD: &[u8] = b"EIKSYSEC\x01";
#[cfg(test)]
const KEYRING_SERVICE: &str = "eiksy-test-only-keyring";
#[cfg(not(test))]
const KEYRING_SERVICE: &str = "com.snakeandgopher.eiksy.rust";
const KEYRING_ACCOUNT: &str = "secure-storage-master-key-v1";
const STORE_FILE: &str = "secrets.v1";

/// Provides the independent random data-encryption key.
pub trait MasterKeyProvider {
    fn load_key(&self) -> Result<Zeroizing<[u8; KEY_LEN]>, SecureStorageError>;
    fn store_key(&self, key: &[u8; KEY_LEN]) -> Result<(), SecureStorageError>;
    fn delete_key(&self) -> Result<(), SecureStorageError>;
}

/// Windows Credential Manager, macOS Keychain, or Linux Secret Service/kernel keyring.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsKeyring;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
impl OsKeyring {
    pub(crate) fn entry() -> Result<linux::Entry, SecureStorageError> {
        linux::Entry::new()
    }
}

#[cfg(not(target_os = "linux"))]
impl OsKeyring {
    pub(crate) fn entry() -> Result<keyring::Entry, SecureStorageError> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
            .map_err(|_| SecureStorageError::KeyringUnavailable)
    }
}

impl MasterKeyProvider for OsKeyring {
    fn load_key(&self) -> Result<Zeroizing<[u8; KEY_LEN]>, SecureStorageError> {
        let bytes = Zeroizing::new(
            Self::entry()?
                .get_secret()
                .map_err(|_| SecureStorageError::KeyringUnavailable)?,
        );
        let key: [u8; KEY_LEN] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| SecureStorageError::KeyringUnavailable)?;
        Ok(Zeroizing::new(key))
    }

    fn store_key(&self, key: &[u8; KEY_LEN]) -> Result<(), SecureStorageError> {
        Self::entry()?
            .set_secret(key)
            .map_err(|_| SecureStorageError::KeyringUnavailable)
    }

    fn delete_key(&self) -> Result<(), SecureStorageError> {
        Self::entry()?
            .delete_credential()
            .map_err(|_| SecureStorageError::KeyringUnavailable)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecureStorageError {
    Io,
    InvalidFormat,
    UnsupportedVersion(u8),
    AuthenticationFailed,
    KeyringUnavailable,
    StoreAlreadyExists,
    StoreNotFound,
    InvalidSecretId,
    SecretTooLarge,
    StoreTooLarge,
    InvalidPayload,
}

impl std::fmt::Display for SecureStorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io => write!(f, "secure storage I/O failed"),
            Self::InvalidFormat => write!(f, "secure storage file has an invalid format"),
            Self::UnsupportedVersion(v) => {
                write!(f, "secure storage format version {v} is not supported")
            }
            Self::AuthenticationFailed => write!(
                f,
                "secure storage authentication failed; data may be damaged"
            ),
            Self::KeyringUnavailable => {
                write!(f, "the operating-system credential store is unavailable")
            }
            Self::StoreAlreadyExists => write!(f, "secure storage already exists"),
            Self::StoreNotFound => write!(f, "secure storage does not exist"),
            Self::InvalidSecretId => write!(f, "secret identifier is invalid"),
            Self::SecretTooLarge => write!(f, "secret exceeds the 1 MiB limit"),
            Self::StoreTooLarge => write!(f, "secure storage exceeds the 16 MiB limit"),
            Self::InvalidPayload => write!(f, "secure storage payload is invalid"),
        }
    }
}

impl std::error::Error for SecureStorageError {}

/// An unlocked, in-memory view. Keep its lifetime short; never serialize or log it.
pub struct EncryptedSecretStore<K: MasterKeyProvider> {
    path: PathBuf,
    key_provider: K,
    master_key: Zeroizing<[u8; KEY_LEN]>,
    secrets: BTreeMap<String, Vec<u8>>,
}

impl<K: MasterKeyProvider> EncryptedSecretStore<K> {
    /// Create a new store without overwriting an existing file.
    pub fn create(
        directory: impl AsRef<Path>,
        key_provider: K,
    ) -> Result<Self, SecureStorageError> {
        let directory = directory.as_ref();
        fs::create_dir_all(directory).map_err(|_| SecureStorageError::Io)?;
        secure_directory_permissions(directory)?;
        let path = directory.join(STORE_FILE);
        if path.exists() {
            return Err(SecureStorageError::StoreAlreadyExists);
        }

        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        OsRng.fill_bytes(key.as_mut());
        key_provider.store_key(&key)?;
        let store = Self {
            path,
            key_provider,
            master_key: key,
            secrets: BTreeMap::new(),
        };
        if let Err(error) = store.persist(true) {
            let _ = store.key_provider.delete_key();
            return Err(error);
        }
        Ok(store)
    }

    /// Open an existing store. Missing OS key material is a hard failure.
    pub fn open(directory: impl AsRef<Path>, key_provider: K) -> Result<Self, SecureStorageError> {
        let path = directory.as_ref().join(STORE_FILE);
        let file = File::open(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                SecureStorageError::StoreNotFound
            } else {
                SecureStorageError::Io
            }
        })?;
        let size = file.metadata().map_err(|_| SecureStorageError::Io)?.len();
        if size > MAX_STORE_BYTES {
            return Err(SecureStorageError::StoreTooLarge);
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(MAX_STORE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| SecureStorageError::Io)?;
        if bytes.len() as u64 > MAX_STORE_BYTES {
            return Err(SecureStorageError::StoreTooLarge);
        }
        if bytes.len() < HEADER_LEN || &bytes[..8] != MAGIC {
            return Err(SecureStorageError::InvalidFormat);
        }
        if bytes[8] != VERSION {
            return Err(SecureStorageError::UnsupportedVersion(bytes[8]));
        }

        let key = key_provider.load_key()?;
        let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref())
            .map_err(|_| SecureStorageError::InvalidFormat)?;
        let nonce = XNonce::from_slice(&bytes[9..HEADER_LEN]);
        let mut plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    nonce,
                    Payload {
                        msg: &bytes[HEADER_LEN..],
                        aad: AAD,
                    },
                )
                .map_err(|_| SecureStorageError::AuthenticationFailed)?,
        );
        let mut secrets: BTreeMap<String, Vec<u8>> =
            serde_json::from_slice(&plaintext).map_err(|_| SecureStorageError::InvalidPayload)?;
        if let Err(error) = validate_secrets(&secrets) {
            for value in secrets.values_mut() {
                value.zeroize();
            }
            return Err(error);
        }
        plaintext.zeroize();

        Ok(Self {
            path,
            key_provider,
            master_key: key,
            secrets,
        })
    }

    /// Store or replace one secret; the encrypted file is atomically replaced.
    pub fn set(&mut self, id: &str, value: &[u8]) -> Result<(), SecureStorageError> {
        validate_id(id)?;
        if value.len() > MAX_SECRET_BYTES {
            return Err(SecureStorageError::SecretTooLarge);
        }
        let previous = self.secrets.insert(id.to_owned(), value.to_vec());
        if let Err(error) = self.persist(false) {
            if let Some(mut new_value) = self.secrets.remove(id) {
                new_value.zeroize();
            }
            if let Some(old_value) = previous {
                self.secrets.insert(id.to_owned(), old_value);
            }
            return Err(error);
        }
        if let Some(mut old_value) = previous {
            old_value.zeroize();
        }
        Ok(())
    }

    /// Return a zeroizing copy. There is intentionally no list or bulk-export API.
    pub fn get(&self, id: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecureStorageError> {
        validate_id(id)?;
        Ok(self
            .secrets
            .get(id)
            .map(|value| Zeroizing::new(value.clone())))
    }

    /// Delete one secret and persist the change.
    pub fn delete(&mut self, id: &str) -> Result<bool, SecureStorageError> {
        validate_id(id)?;
        let Some(mut old_value) = self.secrets.remove(id) else {
            return Ok(false);
        };
        if let Err(error) = self.persist(false) {
            self.secrets.insert(id.to_owned(), old_value);
            return Err(error);
        }
        old_value.zeroize();
        Ok(true)
    }

    fn persist(&self, no_clobber: bool) -> Result<(), SecureStorageError> {
        let mut plaintext = Zeroizing::new(
            serde_json::to_vec(&self.secrets).map_err(|_| SecureStorageError::InvalidPayload)?,
        );
        if plaintext.len() as u64 > MAX_STORE_BYTES {
            return Err(SecureStorageError::StoreTooLarge);
        }
        let cipher = XChaCha20Poly1305::new_from_slice(self.master_key.as_ref())
            .map_err(|_| SecureStorageError::InvalidFormat)?;
        let mut nonce = [0u8; NONCE_LEN];
        OsRng.fill_bytes(&mut nonce);
        let ciphertext = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &plaintext,
                    aad: AAD,
                },
            )
            .map_err(|_| SecureStorageError::InvalidPayload)?;
        plaintext.zeroize();
        if (HEADER_LEN + ciphertext.len()) as u64 > MAX_STORE_BYTES {
            return Err(SecureStorageError::StoreTooLarge);
        }

        let parent = self.path.parent().ok_or(SecureStorageError::Io)?;
        fs::create_dir_all(parent).map_err(|_| SecureStorageError::Io)?;
        secure_directory_permissions(parent)?;
        let mut temp = Builder::new()
            .prefix(".secrets-")
            .tempfile_in(parent)
            .map_err(|_| SecureStorageError::Io)?;
        temp.write_all(MAGIC)
            .and_then(|_| temp.write_all(&[VERSION]))
            .and_then(|_| temp.write_all(&nonce))
            .and_then(|_| temp.write_all(&ciphertext))
            .map_err(|_| SecureStorageError::Io)?;
        temp.as_file()
            .sync_all()
            .map_err(|_| SecureStorageError::Io)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            temp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|_| SecureStorageError::Io)?;
        }

        let result = if no_clobber {
            temp.persist_noclobber(&self.path).map(|_| ())
        } else {
            temp.persist(&self.path).map(|_| ())
        };
        result.map_err(|_| {
            if no_clobber && self.path.exists() {
                SecureStorageError::StoreAlreadyExists
            } else {
                SecureStorageError::Io
            }
        })?;
        sync_directory(parent)
    }
}

impl<K: MasterKeyProvider> Drop for EncryptedSecretStore<K> {
    fn drop(&mut self) {
        for value in self.secrets.values_mut() {
            value.zeroize();
        }
    }
}

fn validate_id(id: &str) -> Result<(), SecureStorageError> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
    {
        return Err(SecureStorageError::InvalidSecretId);
    }
    Ok(())
}

fn validate_secrets(secrets: &BTreeMap<String, Vec<u8>>) -> Result<(), SecureStorageError> {
    for (id, value) in secrets {
        validate_id(id)?;
        if value.len() > MAX_SECRET_BYTES {
            return Err(SecureStorageError::SecretTooLarge);
        }
    }
    Ok(())
}

fn secure_directory_permissions(path: &Path) -> Result<(), SecureStorageError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|_| SecureStorageError::Io)?;
    }
    Ok(())
}

fn sync_directory(path: &Path) -> Result<(), SecureStorageError> {
    #[cfg(unix)]
    File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|_| SecureStorageError::Io)?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{Arc, Mutex},
        time::{SystemTime, UNIX_EPOCH},
    };

    #[derive(Clone, Default)]
    struct TestKeyring(Arc<Mutex<Option<[u8; KEY_LEN]>>>);

    impl MasterKeyProvider for TestKeyring {
        fn load_key(&self) -> Result<Zeroizing<[u8; KEY_LEN]>, SecureStorageError> {
            self.0
                .lock()
                .unwrap()
                .as_ref()
                .copied()
                .map(Zeroizing::new)
                .ok_or(SecureStorageError::KeyringUnavailable)
        }

        fn store_key(&self, key: &[u8; KEY_LEN]) -> Result<(), SecureStorageError> {
            *self.0.lock().unwrap() = Some(*key);
            Ok(())
        }

        fn delete_key(&self) -> Result<(), SecureStorageError> {
            if let Some(mut key) = self.0.lock().unwrap().take() {
                key.zeroize();
            }
            Ok(())
        }
    }

    fn temp_dir() -> PathBuf {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("eiksy-secure-{}-{n}", std::process::id()))
    }

    #[test]
    fn encrypts_and_reopens_secrets_without_plaintext_on_disk() {
        let dir = temp_dir();
        let keyring = TestKeyring::default();
        let mut store = EncryptedSecretStore::create(&dir, keyring.clone()).unwrap();
        store.set("ssh:prod:password", b"never-on-disk").unwrap();
        drop(store);

        let raw = fs::read(dir.join(STORE_FILE)).unwrap();
        assert!(!raw.windows(13).any(|window| window == b"never-on-disk"));
        let reopened = EncryptedSecretStore::open(&dir, keyring).unwrap();
        assert_eq!(
            reopened
                .get("ssh:prod:password")
                .unwrap()
                .unwrap()
                .as_slice(),
            b"never-on-disk"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_ciphertext_tampering() {
        let dir = temp_dir();
        let keys = TestKeyring::default();
        drop(EncryptedSecretStore::create(&dir, keys.clone()).unwrap());
        let path = dir.join(STORE_FILE);
        let mut bytes = fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(path, bytes).unwrap();

        assert!(matches!(
            EncryptedSecretStore::open(&dir, keys),
            Err(SecureStorageError::AuthenticationFailed)
        ));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_key_material_fails_closed() {
        let dir = temp_dir();
        let keys = TestKeyring::default();
        drop(EncryptedSecretStore::create(&dir, keys).unwrap());

        assert!(matches!(
            EncryptedSecretStore::open(&dir, TestKeyring::default()),
            Err(SecureStorageError::KeyringUnavailable)
        ));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn supports_delete_and_reopen() {
        let dir = temp_dir();
        let keys = TestKeyring::default();
        let mut store = EncryptedSecretStore::create(&dir, keys.clone()).unwrap();
        store.set("provider:token", b"secret").unwrap();
        assert!(store.delete("provider:token").unwrap());
        assert!(!store.delete("provider:token").unwrap());
        drop(store);

        assert!(EncryptedSecretStore::open(&dir, keys)
            .unwrap()
            .get("provider:token")
            .unwrap()
            .is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_invalid_ids_and_oversized_values() {
        let dir = temp_dir();
        let mut store = EncryptedSecretStore::create(&dir, TestKeyring::default()).unwrap();
        assert!(matches!(
            store.set("../secret", b"x"),
            Err(SecureStorageError::InvalidSecretId)
        ));
        assert!(matches!(
            store.set("large", &vec![0; MAX_SECRET_BYTES + 1]),
            Err(SecureStorageError::SecretTooLarge)
        ));
        let _ = fs::remove_dir_all(dir);
    }
}
