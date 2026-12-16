//! Core-owned live SSH shell runtime and exclusive view attachment.
use crate::ssh_shell::{SshShellError, SshShellEvent, SshShellHandle, TerminalSize};
use crate::ssh_transport::AuthenticatedSshSession;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::TryRecvError;

const MAX_RUNTIME_SESSION_ID_BYTES: usize = 128;

/// Errors from the core-owned runtime host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeHostError {
    InvalidSessionId,
    DuplicateSession,
    SessionNotFound,
    AlreadyAttached,
    NotAttached,
    Shell(SshShellError),
}

impl std::fmt::Display for RuntimeHostError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSessionId => formatter.write_str("runtime session ID is invalid"),
            Self::DuplicateSession => formatter.write_str("runtime session already exists"),
            Self::SessionNotFound => formatter.write_str("runtime session was not found"),
            Self::AlreadyAttached => {
                formatter.write_str("runtime session already has an attached view")
            }
            Self::NotAttached => formatter.write_str("runtime session has no attached view"),
            Self::Shell(error) => write!(formatter, "SSH shell operation failed: {error:?}"),
        }
    }
}

impl std::error::Error for RuntimeHostError {}

impl From<SshShellError> for RuntimeHostError {
    fn from(error: SshShellError) -> Self {
        Self::Shell(error)
    }
}

struct RuntimeShell {
    handle: SshShellHandle,
}

/// Owns live shell workers independently of the TUI view lifetime.
///
/// Dropping or detaching a view never closes a shell. Only close_session or
/// dropping the host releases the worker and its authenticated SSH transport.
#[derive(Default)]
pub struct RuntimeSessionHost {
    shells: BTreeMap<String, RuntimeShell>,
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
        validate_session_id(&id)?;
        if self.shells.contains_key(&id) {
            return Err(RuntimeHostError::DuplicateSession);
        }
        let handle = SshShellHandle::start(connection, terminal_size)?;
        self.shells.insert(id, RuntimeShell { handle });
        Ok(())
    }

    /// Attach one local view. A second view cannot attach until the first detaches.
    pub fn attach(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        if !self.shells.contains_key(id) {
            return Err(RuntimeHostError::SessionNotFound);
        }
        self.attachments.attach(id)
    }

    /// Detach the local view while keeping the remote shell and worker alive.
    pub fn detach(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        if !self.shells.contains_key(id) {
            return Err(RuntimeHostError::SessionNotFound);
        }
        self.attachments.detach(id)
    }

    pub fn is_attached(&self, id: &str) -> Result<bool, RuntimeHostError> {
        self.shells
            .get(id)
            .map(|_| self.attachments.contains(id))
            .ok_or(RuntimeHostError::SessionNotFound)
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

    /// Poll one event without blocking the UI event loop.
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
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Ok(None),
        }
    }

    /// Explicitly close a remote session and join its worker.
    pub fn close_session(&mut self, id: &str) -> Result<(), RuntimeHostError> {
        let shell = self
            .shells
            .remove(id)
            .ok_or(RuntimeHostError::SessionNotFound)?;
        self.attachments.remove_if_attached(id);
        shell.handle.close()?;
        Ok(())
    }

    pub fn session_ids(&self) -> Vec<&str> {
        self.shells.keys().map(String::as_str).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.shells.is_empty()
    }
}

fn validate_session_id(id: &str) -> Result<(), RuntimeHostError> {
    if id.trim().is_empty() || id.len() > MAX_RUNTIME_SESSION_ID_BYTES {
        return Err(RuntimeHostError::InvalidSessionId);
    }
    Ok(())
}

/// Small, independently testable attachment state used to enforce one view per session.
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
        registry.attach("shell-1").unwrap();
        assert_eq!(
            registry.attach("shell-1"),
            Err(RuntimeHostError::AlreadyAttached)
        );
        registry.detach("shell-1").unwrap();
        registry.attach("shell-1").unwrap();
    }

    #[test]
    fn detach_requires_an_attached_view() {
        let mut registry = AttachmentRegistry::default();
        assert_eq!(
            registry.detach("shell-1"),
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
        assert!(validate_session_id("shell-1").is_ok());
    }
}
