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

enum SftpBackend {
    Libssh2(Sftp),
    #[cfg(any(target_os = "linux", windows))]
    Gssapi(GssapiSftp),
}

pub struct SftpClient {
    backend: SftpBackend,
}

#[cfg(any(target_os = "linux", windows))]
struct GssapiSftp {
    session: russh_sftp::client::SftpSession,
    ssh: std::sync::Arc<russh::client::Handle<crate::ssh_gssapi::VerifiedHostKey>>,
    runtime: std::sync::Arc<tokio::runtime::Runtime>,
    timeout: std::time::Duration,
}

#[cfg(any(target_os = "linux", windows))]
impl GssapiSftp {
    fn run<T>(
        &self,
        future: impl std::future::Future<Output = Result<T, SftpError>>,
    ) -> Result<T, SftpError> {
        self.runtime
            .block_on(async { tokio::time::timeout(self.timeout, future).await })
            .map_err(|_| SftpError::Io)?
    }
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
        #[cfg(any(target_os = "linux", windows))]
        if let Some(connection) = connection.gssapi() {
            use crate::ssh_gssapi::channel_request_succeeded;
            let duration = connection.io_timeout;
            let session = connection.runtime.block_on(async {
                let mut channel =
                    tokio::time::timeout(duration, connection.handle.channel_open_session())
                        .await
                        .map_err(|_| SftpError::Unavailable)?
                        .map_err(|_| SftpError::Unavailable)?;
                tokio::time::timeout(duration, channel.request_subsystem(true, "sftp"))
                    .await
                    .map_err(|_| SftpError::Unavailable)?
                    .map_err(|_| SftpError::Unavailable)?;
                if !channel_request_succeeded(&mut channel, duration).await {
                    return Err(SftpError::Unavailable);
                }
                tokio::time::timeout(
                    duration,
                    russh_sftp::client::SftpSession::new(channel.into_stream()),
                )
                .await
                .map_err(|_| SftpError::Unavailable)?
                .map_err(|_| SftpError::Unavailable)
            })?;
            return Ok(Self {
                backend: SftpBackend::Gssapi(GssapiSftp {
                    session,
                    ssh: connection.handle.clone(),
                    runtime: connection.runtime.clone(),
                    timeout: duration,
                }),
            });
        }
        let sftp = connection
            .session()
            .ok_or(SftpError::Unavailable)?
            .sftp()
            .map_err(|_| SftpError::Unavailable)?;
        Ok(Self {
            backend: SftpBackend::Libssh2(sftp),
        })
    }

    pub fn list_directory(&self, path: &str) -> Result<Vec<String>, SftpError> {
        self.list_directory_entries(path)
            .map(|entries| entries.into_iter().map(|entry| entry.name).collect())
    }

    /// List names and basic metadata without reading file contents.
    pub fn list_directory_entries(&self, path: &str) -> Result<Vec<SftpDirectoryEntry>, SftpError> {
        validate_path(path)?;
        let sftp = match &self.backend {
            SftpBackend::Libssh2(sftp) => sftp,
            #[cfg(any(target_os = "linux", windows))]
            SftpBackend::Gssapi(sftp) => {
                return sftp.run(async {
                    let entries = sftp
                        .session
                        .read_dir(path)
                        .await
                        .map_err(|_| SftpError::Io)?;
                    Ok(entries
                        .filter_map(|entry| {
                            let name = entry.file_name();
                            if name == "." || name == ".." {
                                return None;
                            }
                            let stat = entry.metadata();
                            Some(SftpDirectoryEntry {
                                name,
                                is_directory: stat.file_type().is_dir(),
                                size: stat.size,
                            })
                        })
                        .collect())
                });
            }
        };
        let entries = sftp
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
        validate_path(path)?;
        let sftp = match &self.backend {
            SftpBackend::Libssh2(sftp) => sftp,
            #[cfg(any(target_os = "linux", windows))]
            SftpBackend::Gssapi(sftp) => {
                use tokio::io::AsyncReadExt;
                return sftp.run(async {
                    let file = sftp.session.open(path).await.map_err(|_| SftpError::Io)?;
                    let mut bytes = Vec::new();
                    file.take(MAX_FILE_BYTES as u64 + 1)
                        .read_to_end(&mut bytes)
                        .await
                        .map_err(|_| SftpError::Io)?;
                    if bytes.len() > MAX_FILE_BYTES {
                        return Err(SftpError::FileTooLarge);
                    }
                    Ok(bytes)
                });
            }
        };
        let file = sftp.open(validate_path(path)?).map_err(|_| SftpError::Io)?;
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
        validate_path(path)?;
        let sftp = match &self.backend {
            SftpBackend::Libssh2(sftp) => sftp,
            #[cfg(any(target_os = "linux", windows))]
            SftpBackend::Gssapi(sftp) => {
                use tokio::io::AsyncWriteExt;
                return sftp.run(async {
                    let mut file = sftp.session.create(path).await.map_err(|_| SftpError::Io)?;
                    file.write_all(bytes).await.map_err(|_| SftpError::Io)?;
                    file.shutdown().await.map_err(|_| SftpError::Io)
                });
            }
        };
        let mut file = sftp
            .create(validate_path(path)?)
            .map_err(|_| SftpError::Io)?;
        file.write_all(bytes).map_err(|_| SftpError::Io)?;
        file.flush().map_err(|_| SftpError::Io)
    }

    pub fn create_directory(&self, path: &str) -> Result<(), SftpError> {
        let validated = validate_path(path)?;
        match &self.backend {
            SftpBackend::Libssh2(sftp) => sftp.mkdir(validated, 0o700).map_err(|_| SftpError::Io),
            #[cfg(any(target_os = "linux", windows))]
            SftpBackend::Gssapi(sftp) => sftp.run(async {
                use crate::ssh_gssapi::channel_request_succeeded;
                use russh_sftp::{client::RawSftpSession, protocol::FileAttributes};

                // The high-level mkdir API cannot set the mode atomically.
                // Open a short-lived raw SFTP channel on the same verified SSH
                // connection and send the permissions in SSH_FXP_MKDIR.
                let mut channel = sftp
                    .ssh
                    .channel_open_session()
                    .await
                    .map_err(|_| SftpError::Io)?;
                channel
                    .request_subsystem(true, "sftp")
                    .await
                    .map_err(|_| SftpError::Io)?;
                if !channel_request_succeeded(&mut channel, sftp.timeout).await {
                    return Err(SftpError::Unavailable);
                }
                let raw = RawSftpSession::new(channel.into_stream());
                let result = async {
                    raw.init().await.map_err(|_| SftpError::Io)?;
                    let mut attrs = FileAttributes::empty();
                    attrs.permissions = Some(0o700);
                    raw.mkdir(path, attrs).await.map_err(|_| SftpError::Io)?;
                    Ok(())
                }
                .await;
                let _ = raw.close_session();
                result
            }),
        }
    }
    pub fn remove_file(&self, path: &str) -> Result<(), SftpError> {
        let validated = validate_path(path)?;
        match &self.backend {
            SftpBackend::Libssh2(sftp) => sftp.unlink(validated).map_err(|_| SftpError::Io),
            #[cfg(any(target_os = "linux", windows))]
            SftpBackend::Gssapi(sftp) => sftp.run(async {
                sftp.session
                    .remove_file(path)
                    .await
                    .map_err(|_| SftpError::Io)
            }),
        }
    }
    pub fn remove_directory(&self, path: &str) -> Result<(), SftpError> {
        let validated = validate_path(path)?;
        match &self.backend {
            SftpBackend::Libssh2(sftp) => sftp.rmdir(validated).map_err(|_| SftpError::Io),
            #[cfg(any(target_os = "linux", windows))]
            SftpBackend::Gssapi(sftp) => sftp.run(async {
                sftp.session
                    .remove_dir(path)
                    .await
                    .map_err(|_| SftpError::Io)
            }),
        }
    }
    pub fn rename(&self, source: &str, destination: &str) -> Result<(), SftpError> {
        let source_path = validate_path(source)?;
        let destination_path = validate_path(destination)?;
        match &self.backend {
            SftpBackend::Libssh2(sftp) => sftp
                .rename(source_path, destination_path, None)
                .map_err(|_| SftpError::Io),
            #[cfg(any(target_os = "linux", windows))]
            SftpBackend::Gssapi(sftp) => sftp.run(async {
                sftp.session
                    .rename(source, destination)
                    .await
                    .map_err(|_| SftpError::Io)
            }),
        }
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
