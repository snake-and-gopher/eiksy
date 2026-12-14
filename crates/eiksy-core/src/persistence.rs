//! Versioned persistence for non-secret Rust workspace data.
//!
//! The workspace is owned by the Rust application. It contains profile metadata
//! and ordinary settings only; credentials and AI conversations live elsewhere.

use crate::{
    sessions::{HistoryEntry, SessionProfile},
    settings::AppSettings,
    ssh_auth::validate_ssh_profile,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::Builder;

const FILE_NAME: &str = "workspace.json";
const SCHEMA_VERSION: u32 = 1;
const MAX_WORKSPACE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_HISTORY_ENTRIES: usize = 100;
const MAX_UNIX_TIMESTAMP: u64 = 253_402_300_799;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersistenceError {
    Io(String),
    InvalidJson(String),
    InvalidData(String),
    UnsupportedVersion(u32),
    FileTooLarge,
    AlreadyExists(PathBuf),
}

impl std::fmt::Display for PersistenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(message) => write!(f, "workspace storage I/O error: {message}"),
            Self::InvalidJson(message) => write!(f, "workspace file is invalid JSON: {message}"),
            Self::InvalidData(message) => {
                write!(f, "workspace data validation failed: {message}")
            }
            Self::UnsupportedVersion(version) => {
                write!(f, "workspace schema version {version} is not supported")
            }
            Self::FileTooLarge => write!(f, "workspace file exceeds the 20 MiB limit"),
            Self::AlreadyExists(path) => {
                write!(f, "workspace already exists: {}", path.display())
            }
        }
    }
}

impl std::error::Error for PersistenceError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceDocument {
    pub schema_version: u32,
    pub sessions: Vec<SessionProfile>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    pub settings: AppSettings,
}

impl WorkspaceDocument {
    pub fn new(sessions: Vec<SessionProfile>, settings: AppSettings) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            sessions,
            history: Vec::new(),
            settings,
        }
    }
}

/// A loaded Rust workspace. Saving replaces only this Rust store's file.
#[derive(Debug, Clone)]
pub struct WorkspaceStore {
    directory: PathBuf,
    document: WorkspaceDocument,
}

impl WorkspaceStore {
    /// Open an existing workspace, or return defaults without creating files.
    pub fn open(directory: impl AsRef<Path>) -> Result<Self, PersistenceError> {
        let directory = directory.as_ref().to_path_buf();
        let path = directory.join(FILE_NAME);
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    directory,
                    document: WorkspaceDocument::new(Vec::new(), AppSettings::default()),
                });
            }
            Err(error) => return Err(PersistenceError::Io(format!("{}: {error}", path.display()))),
        };

        let size = file
            .metadata()
            .map_err(|e| PersistenceError::Io(e.to_string()))?
            .len();
        if size > MAX_WORKSPACE_BYTES {
            return Err(PersistenceError::FileTooLarge);
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(MAX_WORKSPACE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| PersistenceError::Io(e.to_string()))?;
        if bytes.len() as u64 > MAX_WORKSPACE_BYTES {
            return Err(PersistenceError::FileTooLarge);
        }

        let document: WorkspaceDocument = serde_json::from_slice(&bytes)
            .map_err(|e| PersistenceError::InvalidJson(e.to_string()))?;
        validate_document(&document)?;
        Ok(Self {
            directory,
            document,
        })
    }

    /// Create a new workspace without replacing an existing workspace file.
    pub fn create(
        directory: impl AsRef<Path>,
        sessions: Vec<SessionProfile>,
        settings: AppSettings,
    ) -> Result<Self, PersistenceError> {
        let directory = directory.as_ref().to_path_buf();
        fs::create_dir_all(&directory)
            .map_err(|e| PersistenceError::Io(format!("{}: {e}", directory.display())))?;
        secure_directory_permissions(&directory)?;
        let document = WorkspaceDocument::new(sessions, settings);
        validate_document(&document)?;
        write_document(&directory, &document, true)?;
        Ok(Self {
            directory,
            document,
        })
    }

    pub fn document(&self) -> &WorkspaceDocument {
        &self.document
    }

    /// Replace in-memory metadata and persist it atomically.
    pub fn replace(
        &mut self,
        sessions: Vec<SessionProfile>,
        settings: AppSettings,
    ) -> Result<(), PersistenceError> {
        let mut document = WorkspaceDocument::new(sessions, settings);
        document.history = self.document.history.clone();
        validate_document(&document)?;
        fs::create_dir_all(&self.directory).map_err(|e| PersistenceError::Io(e.to_string()))?;
        secure_directory_permissions(&self.directory)?;
        write_document(&self.directory, &document, false)?;
        self.document = document;
        Ok(())
    }

    /// Record a successful profile connection without storing runtime handles or secrets.
    /// History is bounded and the profile's last-launched timestamp is updated atomically.
    pub fn record_session_launch(
        &mut self,
        profile_id: &str,
        launched_at: &str,
    ) -> Result<(), PersistenceError> {
        if !valid_unix_timestamp(launched_at) {
            return Err(PersistenceError::InvalidData(
                "session launch timestamp must be a valid Unix timestamp".to_owned(),
            ));
        }
        let mut document = self.document.clone();
        let profile = document
            .sessions
            .iter_mut()
            .find(|profile| profile.id == profile_id)
            .ok_or_else(|| {
                PersistenceError::InvalidData("session profile does not exist".to_owned())
            })?;
        profile.last_launched_at = Some(launched_at.to_owned());
        document.history.push(HistoryEntry {
            profile_id: profile.id.clone(),
            profile_name: profile.name.clone(),
            launched_at: launched_at.to_owned(),
        });
        if document.history.len() > MAX_HISTORY_ENTRIES {
            let excess = document.history.len() - MAX_HISTORY_ENTRIES;
            document.history.drain(..excess);
        }
        validate_document(&document)?;
        fs::create_dir_all(&self.directory)
            .map_err(|e| PersistenceError::Io(e.to_string()))?;
        secure_directory_permissions(&self.directory)?;
        write_document(&self.directory, &document, false)?;
        self.document = document;
        Ok(())
    }

    pub fn save(&self) -> Result<(), PersistenceError> {
        validate_document(&self.document)?;
        fs::create_dir_all(&self.directory).map_err(|e| PersistenceError::Io(e.to_string()))?;
        secure_directory_permissions(&self.directory)?;
        write_document(&self.directory, &self.document, false)
    }

    pub fn file_path(&self) -> PathBuf {
        self.directory.join(FILE_NAME)
    }
}

fn valid_unix_timestamp(value: &str) -> bool {
    value
        .parse::<u64>()
        .is_ok_and(|timestamp| timestamp <= MAX_UNIX_TIMESTAMP)
}

fn validate_document(document: &WorkspaceDocument) -> Result<(), PersistenceError> {
    if document.schema_version != SCHEMA_VERSION {
        return Err(PersistenceError::UnsupportedVersion(
            document.schema_version,
        ));
    }
    if document.history.len() > MAX_HISTORY_ENTRIES {
        return Err(PersistenceError::InvalidData(
            "session history exceeds the 100-entry limit".to_owned(),
        ));
    }
    for (index, entry) in document.history.iter().enumerate() {
        if entry.profile_id.trim().is_empty()
            || entry.profile_id.len() > 256
            || entry.profile_name.trim().is_empty()
            || entry.profile_name.len() > 256
            || !valid_unix_timestamp(&entry.launched_at)
        {
            return Err(PersistenceError::InvalidData(format!(
                "session history entry at index {index} is invalid"
            )));
        }
    }
    let mut ids = HashSet::with_capacity(document.sessions.len());
    for (index, session) in document.sessions.iter().enumerate() {
        if session.id.trim().is_empty() {
            return Err(PersistenceError::InvalidData(format!(
                "session at index {index} has an empty id"
            )));
        }
        if !ids.insert(session.id.as_str()) {
            return Err(PersistenceError::InvalidData(format!(
                "duplicate session id at index {index}"
            )));
        }
        if session.protocol_id == "ssh" {
            validate_ssh_profile(session).map_err(|error| {
                PersistenceError::InvalidData(format!(
                    "SSH authentication for session at index {index}: {error}"
                ))
            })?;
        }
    }
    Ok(())
}

fn write_document(
    directory: &Path,
    document: &WorkspaceDocument,
    no_clobber: bool,
) -> Result<(), PersistenceError> {
    let mut bytes = serde_json::to_vec_pretty(document)
        .map_err(|e| PersistenceError::InvalidJson(e.to_string()))?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_WORKSPACE_BYTES {
        return Err(PersistenceError::FileTooLarge);
    }

    let mut temporary = Builder::new()
        .prefix(".workspace-")
        .tempfile_in(directory)
        .map_err(|e| PersistenceError::Io(e.to_string()))?;
    temporary
        .write_all(&bytes)
        .map_err(|e| PersistenceError::Io(e.to_string()))?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|e| PersistenceError::Io(e.to_string()))?;

    let destination = directory.join(FILE_NAME);
    let result = if no_clobber {
        temporary.persist_noclobber(&destination).map(|_| ())
    } else {
        temporary.persist(&destination).map(|_| ())
    };
    result.map_err(|error| {
        if no_clobber && error.error.kind() == std::io::ErrorKind::AlreadyExists {
            PersistenceError::AlreadyExists(destination)
        } else {
            PersistenceError::Io(error.error.to_string())
        }
    })?;
    sync_directory(directory)?;
    Ok(())
}

fn secure_directory_permissions(directory: &Path) -> Result<(), PersistenceError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))
            .map_err(|e| PersistenceError::Io(e.to_string()))?;
    }
    Ok(())
}

fn sync_directory(directory: &Path) -> Result<(), PersistenceError> {
    #[cfg(unix)]
    File::open(directory)
        .and_then(|file| file.sync_all())
        .map_err(|e| PersistenceError::Io(e.to_string()))?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_dir() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("eiksy-persistence-{}-{nonce}", std::process::id()))
    }

    fn profile(id: &str) -> SessionProfile {
        SessionProfile {
            id: id.into(),
            name: format!("Profile {id}"),
            ..SessionProfile::default()
        }
    }

    #[test]
    fn creates_and_reopens_versioned_workspace() {
        let directory = temp_dir();
        let created =
            WorkspaceStore::create(&directory, vec![profile("prod")], AppSettings::default())
                .unwrap();
        assert_eq!(created.document().schema_version, SCHEMA_VERSION);
        assert_eq!(created.document().settings.theme, "dark");
        let reopened = WorkspaceStore::open(&directory).unwrap();
        assert_eq!(reopened.document().sessions, vec![profile("prod")]);
        assert_eq!(reopened.document().settings.theme, "dark");
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn create_never_overwrites_an_existing_workspace() {
        let directory = temp_dir();
        WorkspaceStore::create(&directory, vec![profile("first")], AppSettings::default()).unwrap();
        let error =
            WorkspaceStore::create(&directory, vec![profile("second")], AppSettings::default())
                .unwrap_err();
        assert!(matches!(error, PersistenceError::AlreadyExists(_)));
        let reopened = WorkspaceStore::open(&directory).unwrap();
        assert_eq!(reopened.document().sessions[0].id, "first");
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn replace_persists_new_state() {
        let directory = temp_dir();
        let mut store =
            WorkspaceStore::create(&directory, vec![profile("first")], AppSettings::default())
                .unwrap();
        store
            .replace(vec![profile("second")], AppSettings::default())
            .unwrap();
        assert_eq!(
            WorkspaceStore::open(&directory)
                .unwrap()
                .document()
                .sessions[0]
                .id,
            "second"
        );
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn opening_missing_store_is_read_only_until_saved() {
        let directory = temp_dir();
        let mut store = WorkspaceStore::open(&directory).unwrap();
        assert!(!directory.exists());
        store
            .replace(vec![profile("first")], AppSettings::default())
            .unwrap();
        assert_eq!(
            WorkspaceStore::open(&directory)
                .unwrap()
                .document()
                .sessions[0]
                .id,
            "first"
        );
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn rejects_unknown_schema_versions() {
        let directory = temp_dir();
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join(FILE_NAME),
            r#"{"schema_version":99,"sessions":[],"settings":{}}"#,
        )
        .unwrap();
        assert!(matches!(
            WorkspaceStore::open(&directory),
            Err(PersistenceError::UnsupportedVersion(99))
        ));
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn rejects_ssh_profiles_with_missing_secret_references() {
        let directory = temp_dir();
        let mut invalid = profile("ssh-prod");
        invalid.protocol_id = "ssh".into();
        invalid.authentication_method = crate::sessions::SshAuthenticationMethod::Password;
        let result = WorkspaceStore::create(&directory, vec![invalid], AppSettings::default());
        assert!(matches!(result, Err(PersistenceError::InvalidData(_))));
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn accepts_ssh_profiles_with_opaque_secret_references() {
        let directory = temp_dir();
        let mut valid = profile("ssh-prod");
        valid.protocol_id = "ssh".into();
        valid.authentication_method = crate::sessions::SshAuthenticationMethod::Password;
        valid.secret_ref = Some("ssh:prod:password".into());
        WorkspaceStore::create(&directory, vec![valid], AppSettings::default()).unwrap();
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn records_session_launch_and_updates_profile_timestamp() {
        let directory = temp_dir();
        let mut store = WorkspaceStore::create(
            &directory,
            vec![profile("prod")],
            AppSettings::default(),
        )
        .unwrap();
        store.record_session_launch("prod", "1797206400").unwrap();
        assert_eq!(
            store.document().sessions[0].last_launched_at.as_deref(),
            Some("1797206400")
        );
        assert_eq!(store.document().history.len(), 1);
        assert_eq!(store.document().history[0].profile_id, "prod");
        let reopened = WorkspaceStore::open(&directory).unwrap();
        assert_eq!(reopened.document().history, store.document().history);
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn profile_replacement_preserves_session_history() {
        let directory = temp_dir();
        let mut store = WorkspaceStore::create(
            &directory,
            vec![profile("first")],
            AppSettings::default(),
        )
        .unwrap();
        store.record_session_launch("first", "1797206400").unwrap();
        store.replace(vec![profile("second")], AppSettings::default()).unwrap();
        assert_eq!(store.document().history.len(), 1);
        assert_eq!(store.document().history[0].profile_id, "first");
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn session_history_is_bounded_to_one_hundred_entries() {
        let directory = temp_dir();
        let mut store = WorkspaceStore::create(
            &directory,
            vec![profile("prod")],
            AppSettings::default(),
        )
        .unwrap();
        for index in 0..105 {
            store
                .record_session_launch("prod", &format!("{}", 1_700_000_000 + index))
                .unwrap();
        }
        assert_eq!(store.document().history.len(), 100);
        assert_eq!(store.document().history[0].launched_at, "1700000005");
        assert_eq!(store.document().history[99].launched_at, "1700000104");
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn missing_history_field_defaults_for_existing_rust_workspace_files() {
        let directory = temp_dir();
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join(FILE_NAME),
            r#"{"schema_version":1,"sessions":[],"settings":{}}"#,
        )
        .unwrap();
        let store = WorkspaceStore::open(&directory).unwrap();
        assert!(store.document().history.is_empty());
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn persisted_metadata_never_contains_secret_fields() {
        let directory = temp_dir();
        let store =
            WorkspaceStore::create(&directory, vec![profile("safe")], AppSettings::default())
                .unwrap();
        let raw = fs::read_to_string(store.file_path()).unwrap();
        assert!(!raw.contains("password"));
        assert!(!raw.contains("vault_token"));
        assert!(!raw.contains("has_password"));
        let _ = fs::remove_dir_all(directory);
    }
}
