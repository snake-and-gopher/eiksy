//! Application-level SSH connection orchestration.
//!
//! Route validation happens before credential resolution. The application
//! connects through this service rather than calling the low-level transport.
use crate::{
    secure_storage::MasterKeyProvider,
    sessions::SessionProfile,
    ssh_auth::{resolve_ssh_authentication, SshAuthenticationError},
    ssh_profiles::{resolve_ssh_route, SshRouteError},
    ssh_transport::{AuthenticatedSshSession, KnownHostsStore, SshTransport, SshTransportError},
    ssh_tunnel::{ProxyJumpTunnel, ProxyJumpTunnelError},
    vault::SecureStorageManager,
};
use std::time::Duration;

#[derive(Debug)]
pub enum SshConnectionError {
    Authentication(SshAuthenticationError),
    Route(SshRouteError),
    Transport(SshTransportError),
    ProxyJumpTunnel(ProxyJumpTunnelError),
}

impl std::fmt::Display for SshConnectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Authentication(error) => write!(f, "{error}"),
            Self::Route(error) => write!(f, "{error}"),
            Self::Transport(error) => write!(f, "{error}"),
            Self::ProxyJumpTunnel(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for SshConnectionError {}

/// Connect a saved/imported profile through its fully validated ProxyJump route.
/// Every hop is host-key checked before its credentials are used. Upstream
/// sessions stay alive in tunnel guards owned by the final authenticated session.
pub fn connect_ssh_profile<K: MasterKeyProvider + Clone>(
    profile: &SessionProfile,
    all_profiles: &[SessionProfile],
    storage: &SecureStorageManager<K>,
    known_hosts: &KnownHostsStore,
    connect_timeout: Duration,
    io_timeout: Duration,
) -> Result<AuthenticatedSshSession, SshConnectionError> {
    let route = resolve_ssh_route(profile, all_profiles).map_err(SshConnectionError::Route)?;
    let route_profiles: Vec<&SessionProfile> = route
        .profile_ids
        .iter()
        .map(|id| {
            all_profiles
                .iter()
                .find(|candidate| candidate.id == *id)
                .or_else(|| (profile.id == *id).then_some(profile))
                .ok_or_else(|| SshConnectionError::Route(SshRouteError::MissingProfile(id.clone())))
        })
        .collect::<Result<_, _>>()?;

    let mut tunnels = Vec::new();
    let mut forwarded_stream = None;

    for index in 0..route_profiles.len().saturating_sub(1) {
        let hop = route_profiles[index];
        let next = route_profiles[index + 1];
        let authentication = resolve_ssh_authentication(hop, storage)
            .map_err(SshConnectionError::Authentication)?;
        let upstream = match forwarded_stream.take() {
            Some(stream) => SshTransport::connect_over_stream(
                hop,
                &authentication,
                known_hosts,
                stream,
                io_timeout,
            ),
            None => SshTransport::connect(
                hop,
                &authentication,
                known_hosts,
                connect_timeout,
                io_timeout,
            ),
        }
        .map_err(SshConnectionError::Transport)?;

        let (stream, tunnel) = ProxyJumpTunnel::open(
            upstream,
            &next.host,
            next.port,
            connect_timeout,
            io_timeout,
        )
        .map_err(SshConnectionError::ProxyJumpTunnel)?;
        forwarded_stream = Some(stream);
        tunnels.push(tunnel);
    }

    let authentication = resolve_ssh_authentication(profile, storage)
        .map_err(SshConnectionError::Authentication)?;
    let mut connection = match forwarded_stream {
        Some(stream) => SshTransport::connect_over_stream(
            profile,
            &authentication,
            known_hosts,
            stream,
            io_timeout,
        ),
        None => SshTransport::connect(
            profile,
            &authentication,
            known_hosts,
            connect_timeout,
            io_timeout,
        ),
    }
    .map_err(SshConnectionError::Transport)?;
    connection.attach_tunnels(tunnels);
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        secure_storage::{MasterKeyProvider, SecureStorageError},
        ssh_profiles::import_openssh_profiles,
    };
    use std::{
        path::PathBuf,
        sync::{Arc, Mutex},
        time::{SystemTime, UNIX_EPOCH},
    };
    use zeroize::Zeroize;

    const KEY_LEN: usize = 32;

    #[derive(Clone, Default)]
    struct TestKeyring(Arc<Mutex<Option<[u8; KEY_LEN]>>>);

    impl MasterKeyProvider for TestKeyring {
        fn load_key(
            &self,
        ) -> std::result::Result<zeroize::Zeroizing<[u8; KEY_LEN]>, SecureStorageError> {
            self.0
                .lock()
                .unwrap()
                .as_ref()
                .copied()
                .map(zeroize::Zeroizing::new)
                .ok_or(SecureStorageError::KeyringUnavailable)
        }

        fn store_key(&self, key: &[u8; KEY_LEN]) -> std::result::Result<(), SecureStorageError> {
            *self.0.lock().unwrap() = Some(*key);
            Ok(())
        }

        fn delete_key(&self) -> std::result::Result<(), SecureStorageError> {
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
        std::env::temp_dir().join(format!("eiksy-ssh-connect-{}-{nonce}", std::process::id()))
    }

    #[test]
    fn proxy_jump_route_is_checked_before_secret_store_access() {
        let directory = temp_dir();
        let storage = SecureStorageManager::new(&directory, TestKeyring::default());
        let profiles = import_openssh_profiles(
            "Host bastion\n HostName bastion.example.net\n User ops\nHost prod\n HostName prod.example.net\n User deploy\n ProxyJump bastion\n",
        );
        let target = profiles
            .iter()
            .find(|profile| profile.id == "prod")
            .unwrap();
        let known_hosts = KnownHostsStore::new(directory.join("known_hosts"));
        let result = connect_ssh_profile(
            target,
            &profiles,
            &storage,
            &known_hosts,
            Duration::from_secs(5),
            Duration::from_secs(5),
        );
        assert!(matches!(result, Err(SshConnectionError::Authentication(_))));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn imported_profiles_do_not_copy_secret_material() {
        let profile =
            import_openssh_profiles("Host local\n HostName localhost\n User operator\n").remove(0);
        assert!(profile.secret_ref.is_none());
        assert!(profile.private_key_passphrase_ref.is_none());
    }
}
