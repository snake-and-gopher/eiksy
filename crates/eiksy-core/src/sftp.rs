//! Bounded SFTP operations over an authenticated SSH connection.
use crate::ssh_transport::AuthenticatedSshSession;
use ssh2::Sftp;
use std::{
    io::{Read, Write},
    path::Path,
};

const MAX_REMOTE_PATH_BYTES: usize = 4096;
const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;

/// Metadata for one remote directory entry. File contents are never loaded while listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SftpDirectoryEntry {
    pub name: String,
    pub is_directory: bool,
    pub size: Option<u64>,
}

pub struct SftpClient {
    sftp: Sftp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SftpError {
    InvalidPath,
    Unavailable,
    FileTooLarge,
    Io,
}

impl std::fmt::Display for SftpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPath => write!(f, "remote path is invalid"),
            Self::Unavailable => write!(f, "SFTP subsystem is unavailable"),
            Self::FileTooLarge => write!(f, "remote file exceeds the 16 MiB limit"),
            Self::Io => write!(f, "SFTP operation failed"),
        }
    }
}
impl std::error::Error for SftpError {}

impl SftpClient {
    pub fn open(connection: &AuthenticatedSshSession) -> Result<Self, SftpError> {
        let sftp = connection
            .session()
            .sftp()
            .map_err(|_| SftpError::Unavailable)?;
        Ok(Self { sftp })
    }

    pub fn list_directory(&self, path: &str) -> Result<Vec<String>, SftpError> {
        self.list_directory_entries(path)
            .map(|entries| entries.into_iter().map(|entry| entry.name).collect())
    }

    /// List names and basic metadata without reading file contents.
    pub fn list_directory_entries(
        &self,
        path: &str,
    ) -> Result<Vec<SftpDirectoryEntry>, SftpError> {
        let entries = self
            .sftp
            .readdir(validate_path(path)?)
            .map_err(|_| SftpError::Io)?;
        let mut result = Vec::new();
        for (entry_path, stat) in entries {
            let Some(name) = entry_path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if name == "." || name == ".." {
                continue;
            }
            let permissions = stat.perm.unwrap_or_default();
            result.push(SftpDirectoryEntry {
                name: name.to_owned(),
                is_directory: permissions & 0o170000 == 0o040000,
                size: stat.size,
            });
        }
        Ok(result)
    }

    pub fn read_file(&self, path: &str) -> Result<Vec<u8>, SftpError> {
        let file = self
            .sftp
            .open(validate_path(path)?)
            .map_err(|_| SftpError::Io)?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| SftpError::Io)?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err(SftpError::FileTooLarge);
        }
        Ok(bytes)
    }

    pub fn write_file(&self, path: &str, bytes: &[u8]) -> Result<(), SftpError> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(SftpError::FileTooLarge);
        }
        let mut file = self
            .sftp
            .create(validate_path(path)?)
            .map_err(|_| SftpError::Io)?;
        file.write_all(bytes).map_err(|_| SftpError::Io)?;
        file.flush().map_err(|_| SftpError::Io)
    }

    pub fn create_directory(&self, path: &str) -> Result<(), SftpError> {
        self.sftp
            .mkdir(validate_path(path)?, 0o700)
            .map_err(|_| SftpError::Io)
    }
    pub fn remove_file(&self, path: &str) -> Result<(), SftpError> {
        self.sftp
            .unlink(validate_path(path)?)
            .map_err(|_| SftpError::Io)
    }
    pub fn remove_directory(&self, path: &str) -> Result<(), SftpError> {
        self.sftp
            .rmdir(validate_path(path)?)
            .map_err(|_| SftpError::Io)
    }
    pub fn rename(&self, source: &str, destination: &str) -> Result<(), SftpError> {
        self.sftp
            .rename(validate_path(source)?, validate_path(destination)?, None)
            .map_err(|_| SftpError::Io)
    }
}

fn validate_path(path: &str) -> Result<&Path, SftpError> {
    if path.is_empty() || path.len() > MAX_REMOTE_PATH_BYTES || path.as_bytes().contains(&0) {
        return Err(SftpError::InvalidPath);
    }
    Ok(Path::new(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_remote_paths() {
        assert!(validate_path("").is_err());
        assert!(validate_path("remote\0file").is_err());
        assert!(validate_path(&"x".repeat(MAX_REMOTE_PATH_BYTES + 1)).is_err());
        assert_eq!(
            validate_path("/var/tmp/file").unwrap(),
            Path::new("/var/tmp/file")
        );
    }

    #[test]
    fn transfer_limit_is_sixteen_mib() {
        assert_eq!(MAX_FILE_BYTES, 16 * 1024 * 1024);
    }
}
