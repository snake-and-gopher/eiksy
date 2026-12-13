//! Explicit, read-only access to individual credentials in the legacy Go vault.
//!
//! The keyring is injected so platform integration can be verified separately.
//! No keyring access occurs until `unlock` is explicitly called. The database
//! adapter remains read-only and this service never enumerates credential names.

use crate::{
    legacy_secrets_db::{LegacySecretsDb, LegacySecretsDbError},
    secure_storage::{decrypt_legacy_secret, unwrap_legacy_master_key, SecureStoreError},
};
use zeroize::Zeroizing;

pub const LEGACY_KEYRING_SERVICE: &str = "eiksy";
pub const LEGACY_KEYRING_ACCOUNT: &str = "master-key";

/// Minimal keyring capability required by the legacy unlock flow.
pub trait LegacyKeyring {
    /// Read one named keyring item. Implementations must not enumerate entries.
    fn get_password(
        &self,
        service: &str,
        account: &str,
    ) -> std::result::Result<String, LegacyKeyringError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyKeyringError {
    NotFound,
    Unavailable(String),
}

impl std::fmt::Display for LegacyKeyringError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(formatter, "legacy master key was not found in the keyring"),
            Self::Unavailable(message) => {
                write!(formatter, "legacy keyring is unavailable: {message}")
            }
        }
    }
}

impl std::error::Error for LegacyKeyringError {}

#[derive(Debug, PartialEq, Eq)]
pub enum LegacyCredentialError {
    Keyring(LegacyKeyringError),
    MasterKeyNotFound,
    InvalidMasterPassword,
    Locked,
    Database(LegacySecretsDbError),
    Crypto(SecureStoreError),
}

impl std::fmt::Display for LegacyCredentialError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Keyring(error) => write!(formatter, "{error}"),
            Self::MasterKeyNotFound => write!(formatter, "legacy master key is not configured"),
            Self::InvalidMasterPassword => write!(formatter, "invalid master password"),
            Self::Locked => write!(formatter, "legacy credential store is locked"),
            Self::Database(error) => write!(formatter, "{error}"),
            Self::Crypto(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for LegacyCredentialError {}

/// An unlocked view of the legacy vault. It can read named secrets, never write.
pub struct LegacyCredentialStore {
    database: LegacySecretsDb,
    master_key: Option<Zeroizing<Vec<u8>>>,
}

impl LegacyCredentialStore {
    /// Unlock using an explicitly supplied keyring capability and master password.
    ///
    /// This reads exactly the legacy `eiksy/master-key` keyring item. It does not
    /// create a key, alter the keyring, or modify the SQLite database.
    pub fn unlock(
        database: LegacySecretsDb,
        keyring: &impl LegacyKeyring,
        master_password: &str,
    ) -> Result<Self, LegacyCredentialError> {
        let wrapped_record = match keyring.get_password(
            LEGACY_KEYRING_SERVICE,
            LEGACY_KEYRING_ACCOUNT,
        ) {
            Ok(record) => Zeroizing::new(record),
            Err(LegacyKeyringError::NotFound) => {
                return Err(LegacyCredentialError::MasterKeyNotFound);
            }
            Err(error) => return Err(LegacyCredentialError::Keyring(error)),
        };

        let master_key = unwrap_legacy_master_key(master_password, &wrapped_record).map_err(
            |error| match error {
                SecureStoreError::InvalidMasterPassword => {
                    LegacyCredentialError::InvalidMasterPassword
                }
                other => LegacyCredentialError::Crypto(other),
            },
        )?;

        Ok(Self {
            database,
            master_key: Some(master_key),
        })
    }

    /// Read and decrypt one named secret. Missing entries return `Ok(None)`.
    pub fn load_secret(
        &self,
        name: &str,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, LegacyCredentialError> {
        let master_key = self
            .master_key
            .as_ref()
            .ok_or(LegacyCredentialError::Locked)?;
        let Some(encrypted_value) = self
            .database
            .load_encrypted_value(name)
            .map_err(LegacyCredentialError::Database)?
        else {
            return Ok(None);
        };

        decrypt_legacy_secret(master_key, &encrypted_value)
            .map(Some)
            .map_err(LegacyCredentialError::Crypto)
    }

    /// Clear the in-memory master key immediately.
    pub fn lock(&mut self) {
        self.master_key = None;
    }

    pub fn is_unlocked(&self) -> bool {
        self.master_key.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::{collections::HashMap, path::PathBuf, sync::Mutex};

    const WRAPPED_MASTER_KEY: &str = r#"{"version":1,"salt":"AAECAwQFBgcICQoLDA0ODw==","nonce":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYX","ciphertext":"SPUvNjl/DKuESqC0dfOeIQda0JLoATgsS8Z3ErgQbQf6Hlh8nXfGLSPWJX0DklK6"}"#;
    const ENCRYPTED_SECRET: &str = r#"{"version":1,"nonce":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYX","ciphertext":"R7flEFGb73GA9XgwjD3tY5VWsPSmLWtZDu2ZyjHghsMGmRYZmA=="}"#;

    struct MemoryKeyring {
        values: HashMap<(String, String), String>,
        calls: Mutex<Vec<(String, String)>>,
    }

    impl MemoryKeyring {
        fn with_master_key() -> Self {
            Self {
                values: HashMap::from([(
                    (
                        LEGACY_KEYRING_SERVICE.to_owned(),
                        LEGACY_KEYRING_ACCOUNT.to_owned(),
                    ),
                    WRAPPED_MASTER_KEY.to_owned(),
                )]),
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl LegacyKeyring for MemoryKeyring {
        fn get_password(
            &self,
            service: &str,
            account: &str,
        ) -> std::result::Result<String, LegacyKeyringError> {
            self.calls
                .lock()
                .unwrap()
                .push((service.to_owned(), account.to_owned()));
            self.values
                .get(&(service.to_owned(), account.to_owned()))
                .cloned()
                .ok_or(LegacyKeyringError::NotFound)
        }
    }

    fn temp_path() -> PathBuf {
        std::env::temp_dir().join(format!(
            "eiksy-legacy-credential-{}-{}.db",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ))
    }

    fn create_database(path: &std::path::Path) {
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch("CREATE TABLE secrets (name TEXT PRIMARY KEY, value TEXT NOT NULL);")
            .unwrap();
        connection
            .execute(
                "INSERT INTO secrets(name, value) VALUES (?1, ?2)",
                rusqlite::params!["fixture", ENCRYPTED_SECRET],
            )
            .unwrap();
    }

    #[test]
    fn explicit_unlock_reads_one_keyring_item_and_decrypts_one_secret() {
        let path = temp_path();
        create_database(&path);
        let database = LegacySecretsDb::open(&path).unwrap();
        let keyring = MemoryKeyring::with_master_key();

        let store =
            LegacyCredentialStore::unlock(database, &keyring, "test-master-password").unwrap();

        assert!(store.is_unlocked());
        assert_eq!(
            *keyring.calls.lock().unwrap(),
            vec![(
                LEGACY_KEYRING_SERVICE.to_owned(),
                LEGACY_KEYRING_ACCOUNT.to_owned()
            )]
        );
        let secret = store.load_secret("fixture").unwrap().unwrap();
        assert_eq!(&*secret, b"legacy-secret-fixture");
        assert!(store.load_secret("missing").unwrap().is_none());
        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn wrong_password_does_not_unlock_the_store() {
        let path = temp_path();
        create_database(&path);
        let database = LegacySecretsDb::open(&path).unwrap();
        let keyring = MemoryKeyring::with_master_key();

        let result = LegacyCredentialStore::unlock(database, &keyring, "wrong-password");
        assert!(matches!(
            result,
            Err(LegacyCredentialError::InvalidMasterPassword)
        ));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn missing_keyring_item_is_reported_without_creating_it() {
        let path = temp_path();
        create_database(&path);
        let database = LegacySecretsDb::open(&path).unwrap();
        let keyring = MemoryKeyring {
            values: HashMap::new(),
            calls: Mutex::new(Vec::new()),
        };

        let result = LegacyCredentialStore::unlock(database, &keyring, "password");
        assert!(matches!(
            result,
            Err(LegacyCredentialError::MasterKeyNotFound)
        ));
        assert_eq!(keyring.calls.lock().unwrap().len(), 1);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn lock_clears_access_to_plaintext_secrets() {
        let path = temp_path();
        create_database(&path);
        let database = LegacySecretsDb::open(&path).unwrap();
        let keyring = MemoryKeyring::with_master_key();
        let mut store =
            LegacyCredentialStore::unlock(database, &keyring, "test-master-password").unwrap();

        store.lock();
        assert!(!store.is_unlocked());
        assert_eq!(
            store.load_secret("fixture").unwrap_err(),
            LegacyCredentialError::Locked
        );
        drop(store);
        let _ = std::fs::remove_file(path);
    }
}
