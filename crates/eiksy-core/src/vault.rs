//! Explicit lifecycle for the Rust-native encrypted secret store.
//!
//! The manager is intentionally UI-independent. It never places secret values
//! in workspace metadata, diagnostics, or serialized application state.

use crate::secure_storage::{EncryptedSecretStore, MasterKeyProvider, SecureStorageError};
use std::{
    fs,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

/// Exact phrase required by the destructive reset operation.
pub const RESET_CONFIRMATION: &str = "RESET EIKSY SECURE STORAGE";

/// Observable lifecycle state. It contains no credential or key material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecureStorageState {
    Uninitialized,
    Locked,
    Unlocked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecureStorageManagerError {
    Storage(SecureStorageError),
    AlreadyUnlocked,
    Locked,
    ResetConfirmationRequired,
    Io,
}

impl std::fmt::Display for SecureStorageManagerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "{error}"),
            Self::AlreadyUnlocked => write!(f, "secure storage is already unlocked"),
            Self::Locked => write!(f, "secure storage is locked"),
            Self::ResetConfirmationRequired => {
                write!(f, "explicit secure-storage reset confirmation is required")
            }
            Self::Io => write!(f, "secure storage reset failed"),
        }
    }
}

impl std::error::Error for SecureStorageManagerError {}

impl From<SecureStorageError> for SecureStorageManagerError {
    fn from(value: SecureStorageError) -> Self {
        Self::Storage(value)
    }
}

/// Owns the unlocked store and controls its in-memory lifetime.
///
/// Dropping or locking the manager drops the decrypted secret map and master
/// key. The manager deliberately exposes no method to enumerate or export all
/// stored secrets.
pub struct SecureStorageManager<K: MasterKeyProvider + Clone> {
    directory: PathBuf,
    key_provider: K,
    store: Option<EncryptedSecretStore<K>>,
}

impl<K: MasterKeyProvider + Clone> SecureStorageManager<K> {
    pub fn new(directory: impl AsRef<Path>, key_provider: K) -> Self {
        Self {
            directory: directory.as_ref().to_path_buf(),
            key_provider,
            store: None,
        }
    }

    pub fn state(&self) -> SecureStorageState {
        if self.store.is_some() {
            SecureStorageState::Unlocked
        } else if self.store_path().is_file() {
            SecureStorageState::Locked
        } else {
            SecureStorageState::Uninitialized
        }
    }

    /// Initialize a brand-new store. Existing data is never overwritten.
    pub fn initialize(&mut self) -> Result<(), SecureStorageManagerError> {
        if self.store.is_some() {
            return Err(SecureStorageManagerError::AlreadyUnlocked);
        }
        let store = EncryptedSecretStore::create(&self.directory, self.key_provider.clone())?;
        self.store = Some(store);
        Ok(())
    }

    /// Unlock an existing store using only its OS-managed key.
    pub fn unlock(&mut self) -> Result<(), SecureStorageManagerError> {
        if self.store.is_some() {
            return Err(SecureStorageManagerError::AlreadyUnlocked);
        }
        let store = EncryptedSecretStore::open(&self.directory, self.key_provider.clone())?;
        self.store = Some(store);
        Ok(())
    }

    /// Drop all decrypted state and the in-memory master key.
    pub fn lock(&mut self) {
        self.store = None;
    }

    pub fn set_secret(&mut self, id: &str, value: &[u8]) -> Result<(), SecureStorageManagerError> {
        self.store
            .as_mut()
            .ok_or(SecureStorageManagerError::Locked)?
            .set(id, value)?;
        Ok(())
    }

    pub fn get_secret(
        &self,
        id: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, SecureStorageManagerError> {
        Ok(self
            .store
            .as_ref()
            .ok_or(SecureStorageManagerError::Locked)?
            .get(id)?)
    }

    pub fn delete_secret(&mut self, id: &str) -> Result<bool, SecureStorageManagerError> {
        Ok(self
            .store
            .as_mut()
            .ok_or(SecureStorageManagerError::Locked)?
            .delete(id)?)
    }

    /// Destructively remove the Rust store and its OS key.
    ///
    /// The exact phrase is required at the core boundary as a second guard
    /// against accidental UI wiring. This is a reset, not a recovery flow:
    /// all locally stored secrets become permanently unavailable.
    pub fn reset(&mut self, confirmation: &str) -> Result<(), SecureStorageManagerError> {
        if confirmation != RESET_CONFIRMATION {
            return Err(SecureStorageManagerError::ResetConfirmationRequired);
        }

        self.lock();
        let path = self.store_path();
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(SecureStorageManagerError::Io),
        }

        self.key_provider.delete_key()?;
        Ok(())
    }

    fn store_path(&self) -> PathBuf {
        self.directory.join("secrets.v1")
    }
}

impl SecureStorageManager<crate::master_password::PasswordKeyring> {
    pub fn password_setup_required(&self) -> Result<bool, SecureStorageManagerError> {
        Ok(self.state() == SecureStorageState::Uninitialized
            || self.key_provider.needs_upgrade()?)
    }

    pub fn unlock_with_password(
        &mut self,
        password: Zeroizing<Vec<u8>>,
    ) -> Result<(), SecureStorageManagerError> {
        self.key_provider.set_password(password)?;
        let result = (|| {
            if self.state() == SecureStorageState::Uninitialized {
                self.initialize()
            } else {
                self.unlock()?;
                self.key_provider.upgrade()?;
                Ok(())
            }
        })();
        self.key_provider.clear();
        if result.is_err() {
            self.lock();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secure_storage::{MasterKeyProvider, SecureStorageError};
    use std::{
        sync::{Arc, Mutex},
        time::{SystemTime, UNIX_EPOCH},
    };
    use zeroize::Zeroize;

    const KEY_LEN: usize = 32;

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
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("eiksy-vault-{}-{nonce}", std::process::id()))
    }

    #[test]
    fn initialize_unlock_and_lock_follow_explicit_lifecycle() {
        let directory = temp_dir();
        let keyring = TestKeyring::default();
        let mut manager = SecureStorageManager::new(&directory, keyring.clone());

        assert_eq!(manager.state(), SecureStorageState::Uninitialized);
        manager.initialize().unwrap();
        assert_eq!(manager.state(), SecureStorageState::Unlocked);
        manager.set_secret("ssh:prod:password", b"secret").unwrap();
        manager.lock();
        assert_eq!(manager.state(), SecureStorageState::Locked);
        assert!(matches!(
            manager.get_secret("ssh:prod:password"),
            Err(SecureStorageManagerError::Locked)
        ));

        manager.unlock().unwrap();
        assert_eq!(manager.state(), SecureStorageState::Unlocked);
        assert_eq!(
            manager
                .get_secret("ssh:prod:password")
                .unwrap()
                .unwrap()
                .as_slice(),
            b"secret"
        );
        manager.lock();
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn refuses_to_initialize_over_existing_store() {
        let directory = temp_dir();
        let keyring = TestKeyring::default();
        let mut first = SecureStorageManager::new(&directory, keyring.clone());
        first.initialize().unwrap();
        first.lock();

        let mut second = SecureStorageManager::new(&directory, keyring);
        assert!(matches!(
            second.initialize(),
            Err(SecureStorageManagerError::Storage(
                SecureStorageError::StoreAlreadyExists
            ))
        ));
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn reset_requires_exact_confirmation_and_removes_store_and_key() {
        let directory = temp_dir();
        let keyring = TestKeyring::default();
        let mut manager = SecureStorageManager::new(&directory, keyring.clone());
        manager.initialize().unwrap();
        manager.set_secret("api:token", b"secret").unwrap();

        assert!(matches!(
            manager.reset("reset"),
            Err(SecureStorageManagerError::ResetConfirmationRequired)
        ));
        assert_eq!(manager.state(), SecureStorageState::Unlocked);

        manager.reset(RESET_CONFIRMATION).unwrap();
        assert_eq!(manager.state(), SecureStorageState::Uninitialized);
        assert!(matches!(
            keyring.load_key(),
            Err(SecureStorageError::KeyringUnavailable)
        ));
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn unlock_fails_closed_when_os_key_is_missing() {
        let directory = temp_dir();
        let keyring = TestKeyring::default();
        let mut initialized = SecureStorageManager::new(&directory, keyring.clone());
        initialized.initialize().unwrap();
        initialized.lock();
        keyring.delete_key().unwrap();

        let mut locked = SecureStorageManager::new(&directory, keyring);
        assert!(matches!(
            locked.unlock(),
            Err(SecureStorageManagerError::Storage(
                SecureStorageError::KeyringUnavailable
            ))
        ));
        assert_eq!(locked.state(), SecureStorageState::Locked);
        let _ = fs::remove_dir_all(directory);
    }
}
