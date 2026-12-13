//! Strictly read-only access to the legacy Go secrets.db.
//!
//! This adapter only retrieves one encrypted envelope by its key. It never
//! enumerates secret names, creates a database, changes schema, or writes data.
//! Decryption remains the responsibility of secure_storage after an explicit
//! master-key unlock flow has been implemented.

use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::path::{Path, PathBuf};

const MAX_DATABASE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SECRET_NAME_BYTES: usize = 256;
const MAX_ENCRYPTED_VALUE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacySecretsDbError {
    Io(String),
    InvalidPath,
    Database(String),
    InvalidSchema(String),
    InvalidSecretName,
    EncryptedValueTooLarge,
}

impl std::fmt::Display for LegacySecretsDbError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(message) => write!(formatter, "legacy secrets database I/O error: {message}"),
            Self::InvalidPath => write!(
                formatter,
                "legacy secrets database path is not a regular file"
            ),
            Self::Database(message) => {
                write!(formatter, "legacy secrets database error: {message}")
            }
            Self::InvalidSchema(message) => write!(
                formatter,
                "legacy secrets database schema is unsupported: {message}"
            ),
            Self::InvalidSecretName => write!(formatter, "secret name is empty or too long"),
            Self::EncryptedValueTooLarge => {
                write!(formatter, "encrypted secret record exceeds the 1 MiB limit")
            }
        }
    }
}

impl std::error::Error for LegacySecretsDbError {}

/// An opened legacy database. The connection itself uses SQLite READ_ONLY.
pub struct LegacySecretsDb {
    path: PathBuf,
    connection: Connection,
}

impl LegacySecretsDb {
    /// Open an existing regular database file without creating or modifying it.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, LegacySecretsDbError> {
        let path = path.as_ref();
        let metadata =
            std::fs::metadata(path).map_err(|error| LegacySecretsDbError::Io(error.to_string()))?;
        if !metadata.is_file() {
            return Err(LegacySecretsDbError::InvalidPath);
        }
        if metadata.len() > MAX_DATABASE_BYTES {
            return Err(LegacySecretsDbError::Io(
                "database exceeds the 128 MiB limit".into(),
            ));
        }

        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?;
        connection
            .busy_timeout(std::time::Duration::from_secs(2))
            .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?;

        validate_schema(&connection)?;
        Ok(Self {
            path: path.to_path_buf(),
            connection,
        })
    }

    /// Return one encrypted JSON envelope. No plaintext is ever produced here.
    pub fn load_encrypted_value(&self, name: &str) -> Result<Option<String>, LegacySecretsDbError> {
        if name.trim().is_empty() || name.len() > MAX_SECRET_NAME_BYTES {
            return Err(LegacySecretsDbError::InvalidSecretName);
        }

        let value: Option<String> = self
            .connection
            .query_row(
                "SELECT value FROM secrets WHERE name = ?1 LIMIT 1",
                params![name],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?;

        if value
            .as_ref()
            .is_some_and(|record| record.len() > MAX_ENCRYPTED_VALUE_BYTES)
        {
            return Err(LegacySecretsDbError::EncryptedValueTooLarge);
        }
        Ok(value)
    }

    /// The canonical path is exposed for diagnostics; secret values are not.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn validate_schema(connection: &Connection) -> Result<(), LegacySecretsDbError> {
    let mut statement = connection
        .prepare("PRAGMA table_info(secrets)")
        .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?;
    let mut rows = statement
        .query([])
        .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?;

    let mut columns = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?
    {
        let name: String = row
            .get(1)
            .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?;
        let data_type: String = row
            .get(2)
            .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?;
        let not_null: i64 = row
            .get(3)
            .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?;
        let primary_key: i64 = row
            .get(5)
            .map_err(|error| LegacySecretsDbError::Database(error.to_string()))?;
        columns.push((name, data_type.to_ascii_uppercase(), not_null, primary_key));
    }

    if columns.len() != 2
        || columns[0] != ("name".into(), "TEXT".into(), 0, 1)
        || columns[1] != ("value".into(), "TEXT".into(), 1, 0)
    {
        return Err(LegacySecretsDbError::InvalidSchema(
            "expected exactly secrets(name TEXT PRIMARY KEY, value TEXT NOT NULL)".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_path() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "eiksy-legacy-secrets-{}-{nonce}.db",
            std::process::id()
        ))
    }

    fn create_database(path: &Path) {
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE secrets (name TEXT PRIMARY KEY, value TEXT NOT NULL);
                 INSERT INTO secrets(name, value) VALUES ('session-password:prod', '{\"version\":1}');",
            )
            .unwrap();
    }

    #[test]
    fn opens_legacy_schema_and_reads_only_the_encrypted_envelope() {
        let path = temp_path();
        create_database(&path);
        let database = LegacySecretsDb::open(&path).unwrap();
        assert_eq!(
            database
                .load_encrypted_value("session-password:prod")
                .unwrap(),
            Some("{\"version\":1}".into())
        );
        assert_eq!(database.load_encrypted_value("missing").unwrap(), None);
        drop(database);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn missing_database_is_not_created() {
        let path = temp_path();
        assert!(LegacySecretsDb::open(&path).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn rejects_unexpected_schema() {
        let path = temp_path();
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch("CREATE TABLE secrets (name TEXT, value BLOB);")
            .unwrap();
        drop(connection);
        assert!(matches!(
            LegacySecretsDb::open(&path),
            Err(LegacySecretsDbError::InvalidSchema(_))
        ));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn rejects_invalid_names_before_querying() {
        let path = temp_path();
        create_database(&path);
        let database = LegacySecretsDb::open(&path).unwrap();
        assert_eq!(
            database.load_encrypted_value("  ").unwrap_err(),
            LegacySecretsDbError::InvalidSecretName
        );
        assert_eq!(
            database
                .load_encrypted_value(&"x".repeat(MAX_SECRET_NAME_BYTES + 1))
                .unwrap_err(),
            LegacySecretsDbError::InvalidSecretName
        );
        drop(database);
        let _ = fs::remove_file(path);
    }
}
