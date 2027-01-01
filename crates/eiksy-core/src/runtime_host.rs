//! Core-owned live SSH shell and SFTP runtimes with exclusive view attachment.
use crate::{
    runtime_sftp::{RuntimeSftpError, RuntimeSftpEvent, RuntimeSftpWorker},
    ssh_shell::{SshShellError, SshShellEvent, SshShellHandle, TerminalSize},
    ssh_transport::AuthenticatedSshSession,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::TryRecvError;

const MAX_RUNTIME_SESSION_ID_BYTES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeHostError {
    InvalidSessionId,
    DuplicateSession,
    SessionNotFound,
    AlreadyAttached,
    NotAttached,
    Shell(SshShellError),
    Sftp(RuntimeSftpError),
}
impl std::fmt::Display for RuntimeHostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSessionId => f.write_str("runtime session ID is invalid"),
            Self::DuplicateSession => f.write_str("runtime session already exists"),
            Self::SessionNotFound => f.write_str("runtime session was not found"),
            Self::AlreadyAttached => f.write_str("runtime session already has an attached view"),
            Self::NotAttached => f.write_str("runtime session has no attached view"),
            Self::Shell(error) => write!(f, "SSH shell operation failed: {error:?}"),
            Self::Sftp(error) => write!(f, "SFTP operation failed: {error}"),
        }
    }
}
impl std::error::Error for RuntimeHostError {}
impl From<SshShellError> for RuntimeHostError {
    fn from(error: SshShellError) -> Self {
        Self::Shell(error)
    }
}
impl From<RuntimeSftpError> for RuntimeHostError {
    fn from(error: RuntimeSftpError) -> Self {
        Self::Sftp(error)
    }
}

struct RuntimeShell {
    handle: SshShellHandle,
}

/// Owns live SSH resources independently of UI view lifetimes.
#[derive(Default)]
pub struct RuntimeSessionHost {
    shells: BTreeMap<String, RuntimeShell>,
    sftp: BTreeMap<String, RuntimeSftpWorker>,
    attachments: AttachmentRegistry,
}
impl RuntimeSessionHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_shell(
        &mut self,
        id: impl Into<String>,
        connection: AuthenticatedSshSession,
        terminal_size: TerminalSize,
    ) -> Result<(), RuntimeHostError> {
        let id = id.into();
        self.validate_new_session(&id)?;
        let handle = SshShellHandle::start(connection, terminal_size)?;
        self.shells.insert(id, RuntimeShell { handle });
        Ok(())
    }

    /// Start a core-owned SFTP worker for a connected SSH transport.
    pub fn start_sftp(
        &mut self,
        id: impl Into<String>,
        connection: AuthenticatedSshSession,
    ) -> Result<(), RuntimeHostError> {
        let id = id.into();
        self.validate_new_session(&id)?;
        let worker = RuntimeSftpWorker::start(connection)?;
        self.sftp.insert(id, worker);
        Ok(())
    }

    fn validate_new_session(&self, id: &str) -> Result<(), RuntimeHostError> {
        validate_session_id(id)?;
        if self.shells.contains_key(id) || self.sftp.contains_key(id) {
            return Err(RuntimeHostError::DuplicateSession);
        }
        Ok(())
    }

    pub fn attach(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        if !self.shells.contains_key(id) {
            return Err(RuntimeHostError::SessionNotFound);
        }
        self.attachments.attach(id)
    }
    pub fn detach(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        if !self.shells.contains_key(id) {
            return Err(RuntimeHostError::SessionNotFound);
        }
        self.attachments.detach(id)
    }
    pub fn attach_sftp(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        if !self.sftp.contains_key(id) {
            return Err(RuntimeHostError::SessionNotFound);
        }
        self.attachments.attach(id)
    }
    pub fn detach_sftp(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        if !self.sftp.contains_key(id) {
            return Err(RuntimeHostError::SessionNotFound);
        }
        self.attachments.detach(id)
    }

    pub fn is_attached(&self, id: &str) -> Result<bool, RuntimeHostError> {
        if !self.shells.contains_key(id) && !self.sftp.contains_key(id) {
            return Err(RuntimeHostError::SessionNotFound);
        }
        Ok(self.attachments.contains(id))
    }

    pub fn send_input(&self, id: &str, bytes: &[u8]) -> Result<(), RuntimeHostError> {
        let shell = self
            .shells
            .get(id)
            .ok_or(RuntimeHostError::SessionNotFound)?;
        if !self.attachments.contains(id) {
            return Err(RuntimeHostError::NotAttached);
        }
        shell.handle.send_input(bytes)?;
        Ok(())
    }
    pub fn resize(&self, id: &str, size: TerminalSize) -> Result<(), RuntimeHostError> {
        let shell = self
            .shells
            .get(id)
            .ok_or(RuntimeHostError::SessionNotFound)?;
        if !self.attachments.contains(id) {
            return Err(RuntimeHostError::NotAttached);
        }
        shell.handle.resize(size)?;
        Ok(())
    }
    pub fn try_recv_event(&self, id: &str) -> Result<Option<SshShellEvent>, RuntimeHostError> {
        let shell = self
            .shells
            .get(id)
            .ok_or(RuntimeHostError::SessionNotFound)?;
        if !self.attachments.contains(id) {
            return Err(RuntimeHostError::NotAttached);
        }
        match shell.handle.events().try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => Ok(None),
        }
    }

    pub fn sftp_list_directory(
        &self,
        id: &str,
        path: impl Into<String>,
    ) -> Result<(), RuntimeHostError> {
        self.require_sftp_attached(id)?.list_directory(path)?;
        Ok(())
    }
    pub fn sftp_download(
        &self,
        id: &str,
        remote: impl Into<String>,
    ) -> Result<(), RuntimeHostError> {
        self.require_sftp_attached(id)?.download(remote)?;
        Ok(())
    }
    pub fn sftp_upload(
        &self,
        id: &str,
        remote: impl Into<String>,
        bytes: Vec<u8>,
    ) -> Result<(), RuntimeHostError> {
        self.require_sftp_attached(id)?.upload(remote, bytes)?;
        Ok(())
    }
    pub fn sftp_try_recv_event(
        &self,
        id: &str,
    ) -> Result<Option<RuntimeSftpEvent>, RuntimeHostError> {
        Ok(self.require_sftp_attached(id)?.try_recv_event()?)
    }
    pub fn require_sftp_attached(&self, id: &str) -> Result<&RuntimeSftpWorker, RuntimeHostError> {
        let worker = self.sftp.get(id).ok_or(RuntimeHostError::SessionNotFound)?;
        if !self.attachments.contains(id) {
            return Err(RuntimeHostError::NotAttached);
        }
        Ok(worker)
    }

    /// Explicitly close a remote session and join its worker.
    pub fn close_session(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        self.attachments.remove_if_attached(id);
        if let Some(shell) = self.shells.remove(id) {
            shell.handle.close()?;
            return Ok(());
        }
        if let Some(worker) = self.sftp.remove(id) {
            worker.close();
            return Ok(());
        }
        Err(RuntimeHostError::SessionNotFound)
    }

    pub fn session_ids(&self) -> Vec<&str> {
        self.shells
            .keys()
            .chain(self.sftp.keys())
            .map(String::as_str)
            .collect()
    }
    pub fn is_empty(&self) -> bool {
        self.shells.is_empty() && self.sftp.is_empty()
    }
}

fn validate_session_id(id: &str) -> Result<(), RuntimeHostError> {
    if id.trim().is_empty() || id.len() > MAX_RUNTIME_SESSION_ID_BYTES {
        return Err(RuntimeHostError::InvalidSessionId);
    }
    Ok(())
}

#[derive(Debug, Default)]
struct AttachmentRegistry {
    attached: BTreeSet<String>,
}
impl AttachmentRegistry {
    fn attach(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        if !self.attached.insert(id.to_owned()) {
            return Err(RuntimeHostError::AlreadyAttached);
        }
        Ok(())
    }
    fn detach(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        if !self.attached.remove(id) {
            return Err(RuntimeHostError::NotAttached);
        }
        Ok(())
    }
    fn contains(&self, id: &str) -> bool {
        self.attached.contains(id)
    }
    fn remove_if_attached(&mut self, id: &str) {
        self.attached.remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_is_exclusive_and_detach_allows_reattach() {
        let mut registry = AttachmentRegistry::default();
        registry.attach("session-1").unwrap();
        assert_eq!(
            registry.attach("session-1"),
            Err(RuntimeHostError::AlreadyAttached)
        );
        registry.detach("session-1").unwrap();
        registry.attach("session-1").unwrap();
    }

    #[test]
    fn detach_requires_an_attached_view() {
        let mut registry = AttachmentRegistry::default();
        assert_eq!(
            registry.detach("session-1"),
            Err(RuntimeHostError::NotAttached)
        );
    }

    #[test]
    fn session_ids_are_bounded_and_non_empty() {
        assert_eq!(
            validate_session_id(""),
            Err(RuntimeHostError::InvalidSessionId)
        );
        assert_eq!(
            validate_session_id(&"x".repeat(MAX_RUNTIME_SESSION_ID_BYTES + 1)),
            Err(RuntimeHostError::InvalidSessionId)
        );
        assert!(validate_session_id("session-1").is_ok());
    }

    #[test]
    fn attachment_registry_is_shared_by_shell_and_sftp_views() {
        let mut registry = AttachmentRegistry::default();
        registry.attach("sftp-1").unwrap();
        assert_eq!(
            registry.attach("sftp-1"),
            Err(RuntimeHostError::AlreadyAttached)
        );
        registry.detach("sftp-1").unwrap();
        registry.attach("sftp-1").unwrap();
    }
}
