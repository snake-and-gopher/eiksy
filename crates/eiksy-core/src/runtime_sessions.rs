//! In-memory lifecycle registry for live SSH and SFTP runtime sessions.
//!
//! This registry is deliberately separate from persisted profile/history data.
//! It stores no credentials, sockets, SSH handles, or terminal bytes. Transport
//! workers remain owned by their runtime adapters; this service provides the
//! shared, validated lifecycle state used by TUI and future Tauri adapters.

use std::collections::BTreeMap;

const MAX_SESSION_ID_BYTES: usize = 128;
const MAX_PROFILE_ID_BYTES: usize = 256;
const MAX_PROFILE_NAME_BYTES: usize = 256;

/// Stable identifier assigned to one runtime-session instance.
pub type RuntimeSessionId = String;

/// User-visible lifecycle state for a runtime session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSessionState {
    Connecting,
    Connected,
    Disconnected,
}

/// Type of interactive runtime session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSessionProtocol {
    SshShell,
    Sftp,
}

/// Non-secret runtime-session metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSessionInfo {
    pub id: RuntimeSessionId,
    pub profile_id: String,
    pub profile_name: String,
    pub protocol: RuntimeSessionProtocol,
    pub state: RuntimeSessionState,
    pub connected_at: Option<u64>,
    pub disconnected_at: Option<u64>,
}

/// Errors returned when a lifecycle transition is invalid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSessionError {
    InvalidId,
    InvalidProfile,
    DuplicateId,
    NotFound,
    InvalidTransition,
    InvalidTimestamp,
}

impl std::fmt::Display for RuntimeSessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::InvalidId => "runtime session ID is invalid",
            Self::InvalidProfile => "runtime session profile is invalid",
            Self::DuplicateId => "runtime session ID already exists",
            Self::NotFound => "runtime session was not found",
            Self::InvalidTransition => "runtime session lifecycle transition is invalid",
            Self::InvalidTimestamp => "runtime session timestamp is invalid",
        };
        f.write_str(message)
    }
}

impl std::error::Error for RuntimeSessionError {}

/// Process-local registry for active and disconnected runtime sessions.
///
/// Closing a session removes it from the registry. A reconnect is represented
/// by moving a disconnected entry back to Connecting, then Connected after
/// transport establishment succeeds. Failed attempts can return to Disconnected.
#[derive(Debug, Default)]
pub struct RuntimeSessionManager {
    sessions: BTreeMap<RuntimeSessionId, RuntimeSessionInfo>,
}

impl RuntimeSessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(
        &mut self,
        id: impl Into<String>,
        profile_id: impl Into<String>,
        profile_name: impl Into<String>,
    ) -> Result<RuntimeSessionId, RuntimeSessionError> {
        self.begin_with_protocol(id, profile_id, profile_name, RuntimeSessionProtocol::SshShell)
    }

    pub fn begin_with_protocol(
        &mut self,
        id: impl Into<String>,
        profile_id: impl Into<String>,
        profile_name: impl Into<String>,
        protocol: RuntimeSessionProtocol,
    ) -> Result<RuntimeSessionId, RuntimeSessionError> {
        let id = id.into();
        let profile_id = profile_id.into();
        let profile_name = profile_name.into();
        if id.trim().is_empty() || id.len() > MAX_SESSION_ID_BYTES {
            return Err(RuntimeSessionError::InvalidId);
        }
        if profile_id.trim().is_empty()
            || profile_id.len() > MAX_PROFILE_ID_BYTES
            || profile_name.trim().is_empty()
            || profile_name.len() > MAX_PROFILE_NAME_BYTES
        {
            return Err(RuntimeSessionError::InvalidProfile);
        }
        if self.sessions.contains_key(&id) {
            return Err(RuntimeSessionError::DuplicateId);
        }
        self.sessions.insert(
            id.clone(),
            RuntimeSessionInfo {
                id: id.clone(),
                profile_id,
                profile_name,
                protocol,
                state: RuntimeSessionState::Connecting,
                connected_at: None,
                disconnected_at: None,
            },
        );
        Ok(id)
    }

    pub fn mark_connected(
        &mut self,
        id: &str,
        connected_at: u64,
    ) -> Result<(), RuntimeSessionError> {
        validate_timestamp(connected_at)?;
        let session = self
            .sessions
            .get_mut(id)
            .ok_or(RuntimeSessionError::NotFound)?;
        if session.state != RuntimeSessionState::Connecting {
            return Err(RuntimeSessionError::InvalidTransition);
        }
        session.state = RuntimeSessionState::Connected;
        session.connected_at = Some(connected_at);
        session.disconnected_at = None;
        Ok(())
    }

    pub fn mark_disconnected(
        &mut self,
        id: &str,
        disconnected_at: u64,
    ) -> Result<(), RuntimeSessionError> {
        validate_timestamp(disconnected_at)?;
        let session = self
            .sessions
            .get_mut(id)
            .ok_or(RuntimeSessionError::NotFound)?;
        if session.state != RuntimeSessionState::Connected {
            return Err(RuntimeSessionError::InvalidTransition);
        }
        session.state = RuntimeSessionState::Disconnected;
        session.disconnected_at = Some(disconnected_at);
        Ok(())
    }

    /// Record a failed initial or reconnect attempt without claiming success.
    pub fn mark_connect_failed(
        &mut self,
        id: &str,
        failed_at: u64,
    ) -> Result<(), RuntimeSessionError> {
        validate_timestamp(failed_at)?;
        let session = self
            .sessions
            .get_mut(id)
            .ok_or(RuntimeSessionError::NotFound)?;
        if session.state != RuntimeSessionState::Connecting {
            return Err(RuntimeSessionError::InvalidTransition);
        }
        session.state = RuntimeSessionState::Disconnected;
        session.disconnected_at = Some(failed_at);
        Ok(())
    }

    /// Start a new connection attempt for an existing disconnected session.
    pub fn begin_reconnect(&mut self, id: &str) -> Result<(), RuntimeSessionError> {
        let session = self
            .sessions
            .get_mut(id)
            .ok_or(RuntimeSessionError::NotFound)?;
        if session.state != RuntimeSessionState::Disconnected {
            return Err(RuntimeSessionError::InvalidTransition);
        }
        session.state = RuntimeSessionState::Connecting;
        session.disconnected_at = None;
        Ok(())
    }

    /// Close and forget a runtime session. This does not delete its profile.
    pub fn close(&mut self, id: &str) -> Result<RuntimeSessionInfo, RuntimeSessionError> {
        self.sessions
            .remove(id)
            .ok_or(RuntimeSessionError::NotFound)
    }

    pub fn get(&self, id: &str) -> Option<&RuntimeSessionInfo> {
        self.sessions.get(id)
    }

    pub fn list(&self) -> Vec<&RuntimeSessionInfo> {
        self.sessions.values().collect()
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }
}

fn validate_timestamp(timestamp: u64) -> Result<(), RuntimeSessionError> {
    if timestamp > 253_402_300_799 {
        return Err(RuntimeSessionError::InvalidTimestamp);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager_with_connected_session() -> RuntimeSessionManager {
        let mut manager = RuntimeSessionManager::new();
        manager.begin("session-1", "prod", "Production").unwrap();
        manager.mark_connected("session-1", 1_797_206_400).unwrap();
        manager
    }

    #[test]
    fn tracks_connect_disconnect_reconnect_and_close() {
        let mut manager = RuntimeSessionManager::new();
        manager.begin("session-1", "prod", "Production").unwrap();
        assert_eq!(
            manager.get("session-1").unwrap().state,
            RuntimeSessionState::Connecting
        );
        manager.mark_connected("session-1", 100).unwrap();
        manager.mark_disconnected("session-1", 200).unwrap();
        manager.begin_reconnect("session-1").unwrap();
        manager.mark_connected("session-1", 300).unwrap();
        let closed = manager.close("session-1").unwrap();
        assert_eq!(closed.profile_id, "prod");
        assert!(manager.is_empty());
    }

    #[test]
    fn rejects_invalid_transitions_and_duplicate_ids() {
        let mut manager = manager_with_connected_session();
        assert_eq!(
            manager.begin("session-1", "prod", "Production"),
            Err(RuntimeSessionError::DuplicateId)
        );
        assert_eq!(
            manager.begin_reconnect("session-1"),
            Err(RuntimeSessionError::InvalidTransition)
        );
        assert_eq!(
            manager.mark_connected("missing", 1),
            Err(RuntimeSessionError::NotFound)
        );
    }

    #[test]
    fn failed_reconnect_can_return_to_disconnected_state() {
        let mut manager = manager_with_connected_session();
        manager.mark_disconnected("session-1", 200).unwrap();
        manager.begin_reconnect("session-1").unwrap();
        manager.mark_connect_failed("session-1", 300).unwrap();
        assert_eq!(
            manager.get("session-1").unwrap().state,
            RuntimeSessionState::Disconnected
        );
        assert_eq!(manager.get("session-1").unwrap().disconnected_at, Some(300));
    }

    #[test]
    fn validates_metadata_and_timestamps() {
        let mut manager = RuntimeSessionManager::new();
        assert_eq!(
            manager.begin("", "prod", "Production"),
            Err(RuntimeSessionError::InvalidId)
        );
        assert_eq!(
            manager.begin("session-1", "", "Production"),
            Err(RuntimeSessionError::InvalidProfile)
        );
        manager.begin("session-1", "prod", "Production").unwrap();
        assert_eq!(
            manager.mark_connected("session-1", u64::MAX),
            Err(RuntimeSessionError::InvalidTimestamp)
        );
    }

    #[test]
    fn tracks_sftp_sessions_and_preserves_protocol_on_reconnect() {
        let mut manager = RuntimeSessionManager::new();
        manager
            .begin_with_protocol(
                "sftp-1",
                "prod",
                "Production",
                RuntimeSessionProtocol::Sftp,
            )
            .unwrap();
        assert_eq!(
            manager.get("sftp-1").unwrap().protocol,
            RuntimeSessionProtocol::Sftp
        );
        manager.mark_connected("sftp-1", 100).unwrap();
        manager.mark_disconnected("sftp-1", 200).unwrap();
        manager.begin_reconnect("sftp-1").unwrap();
        manager.mark_connected("sftp-1", 300).unwrap();
        assert_eq!(
            manager.get("sftp-1").unwrap().protocol,
            RuntimeSessionProtocol::Sftp
        );
    }

    #[test]
    fn close_does_not_delete_or_mutate_profile_metadata() {
        let mut manager = manager_with_connected_session();
        let closed = manager.close("session-1").unwrap();
        assert_eq!(closed.profile_name, "Production");
        assert_eq!(closed.state, RuntimeSessionState::Connected);
    }
}
