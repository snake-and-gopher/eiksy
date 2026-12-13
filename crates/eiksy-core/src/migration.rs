//! Read-only preview of legacy Go workspace data.
//! This slice never opens secrets.db or the OS keyring and never writes files.

use crate::{sessions::SessionProfile, settings::AppSettings};
use serde::Deserialize;
use std::{
    collections::HashSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_SESSIONS_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationError {
    Io(String),
    InvalidJson { file: &'static str, message: String },
    InvalidData(String),
    FileTooLarge(&'static str),
}

impl std::fmt::Display for MigrationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(message) => write!(formatter, "cannot read legacy data: {message}"),
            Self::InvalidJson { file, message } => {
                write!(formatter, "{file} is not valid legacy JSON: {message}")
            }
            Self::InvalidData(message) => {
                write!(formatter, "legacy data validation failed: {message}")
            }
            Self::FileTooLarge(file) => write!(formatter, "{file} exceeds the import size limit"),
        }
    }
}

impl std::error::Error for MigrationError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationPreview {
    pub source_directory: PathBuf,
    pub sessions: Vec<SessionProfile>,
    pub settings: AppSettings,
}

#[derive(Deserialize)]
struct LegacySettingsFile {
    #[serde(flatten)]
    settings: AppSettings,
}

/// Parse and validate legacy sessions.json and settings.json without modifying
/// either the source or destination. Both files must be present.
pub fn inspect_legacy_directory(
    directory: impl AsRef<Path>,
) -> Result<MigrationPreview, MigrationError> {
    let directory = directory.as_ref();
    let session_bytes = read_bounded(
        &directory.join("sessions.json"),
        MAX_SESSIONS_BYTES,
        "sessions.json",
    )?;
    let settings_bytes = read_bounded(
        &directory.join("settings.json"),
        MAX_SETTINGS_BYTES,
        "settings.json",
    )?;

    let sessions: Vec<SessionProfile> =
        serde_json::from_slice(&session_bytes).map_err(|error| MigrationError::InvalidJson {
            file: "sessions.json",
            message: error.to_string(),
        })?;
    validate_sessions(&sessions)?;

    let legacy: LegacySettingsFile =
        serde_json::from_slice(&settings_bytes).map_err(|error| MigrationError::InvalidJson {
            file: "settings.json",
            message: error.to_string(),
        })?;
    let mut settings = legacy.settings;
    settings.apply_legacy_defaults();

    Ok(MigrationPreview {
        source_directory: directory.to_path_buf(),
        sessions,
        settings,
    })
}

fn read_bounded(path: &Path, limit: u64, label: &'static str) -> Result<Vec<u8>, MigrationError> {
    let file = File::open(path)
        .map_err(|error| MigrationError::Io(format!("{}: {error}", path.display())))?;
    let size = file
        .metadata()
        .map_err(|error| MigrationError::Io(error.to_string()))?
        .len();
    if size > limit {
        return Err(MigrationError::FileTooLarge(label));
    }

    let mut bytes = Vec::with_capacity(size as usize);
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| MigrationError::Io(error.to_string()))?;
    if bytes.len() as u64 > limit {
        return Err(MigrationError::FileTooLarge(label));
    }
    Ok(bytes)
}

fn validate_sessions(sessions: &[SessionProfile]) -> Result<(), MigrationError> {
    let mut ids = HashSet::with_capacity(sessions.len());
    for (index, session) in sessions.iter().enumerate() {
        if session.id.trim().is_empty() {
            return Err(MigrationError::InvalidData(format!(
                "session at index {index} has an empty id"
            )));
        }
        if !ids.insert(session.id.as_str()) {
            return Err(MigrationError::InvalidData(format!(
                "duplicate session id at index {index}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temporary_directory() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "eiksy-migration-test-{}-{nonce}",
            std::process::id()
        ))
    }

    #[test]
    fn preview_is_read_only_and_excludes_secrets() {
        let directory = temporary_directory();
        fs::create_dir_all(&directory).unwrap();
        let sessions = r#"[{"id":"prod","name":"Production","protocolId":"ssh","host":"prod.example","port":22,"username":"deploy","password":"do-not-copy"}]"#;
        let settings = r#"{"theme":"dark","defaultProtocol":"ssh","vaultToken":"do-not-copy","aiState":{"messages":[{"content":"private"}]}}"#;
        fs::write(directory.join("sessions.json"), sessions).unwrap();
        fs::write(directory.join("settings.json"), settings).unwrap();

        let preview = inspect_legacy_directory(&directory).unwrap();
        assert_eq!(preview.sessions.len(), 1);
        assert_eq!(preview.sessions[0].id, "prod");
        assert_eq!(preview.settings.theme, "dark");
        assert_eq!(
            fs::read_to_string(directory.join("sessions.json")).unwrap(),
            sessions
        );
        assert_eq!(
            fs::read_to_string(directory.join("settings.json")).unwrap(),
            settings
        );

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn duplicate_session_ids_are_rejected() {
        let directory = temporary_directory();
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("sessions.json"),
            r#"[{"id":"same","name":"One"},{"id":"same","name":"Two"}]"#,
        )
        .unwrap();
        fs::write(directory.join("settings.json"), "{}").unwrap();

        let error = inspect_legacy_directory(&directory).unwrap_err();
        assert!(error.to_string().contains("duplicate session id"));
        let _ = fs::remove_dir_all(directory);
    }
}
