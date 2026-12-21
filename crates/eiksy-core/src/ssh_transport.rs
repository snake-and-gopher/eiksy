//! Native SSH connection establishment with strict host-key verification.
//!
//! Unknown host keys are returned as observations for explicit user approval.
//! A changed key is always rejected; this module never silently trusts a server.

use crate::{
    sessions::{SessionProfile, SshAuthenticationMethod},
    ssh_auth::{validate_ssh_profile, ResolvedSshAuthentication, SshAuthenticationError},
    ssh_tunnel::ProxyJumpTunnel,
};
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine as _};
use ssh2::{CheckResult, HashType, HostKeyType, KnownHostFileKind, Session};
use std::{
    fmt, fs,
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    str,
    time::Duration,
};

/// An observed server identity that may be pinned only after explicit approval.
///
/// The raw host key is intentionally private and this value is not serializable.
pub struct HostKeyObservation {
    host: String,
    port: u16,
    key: Vec<u8>,
    key_type: HostKeyType,
    fingerprint: String,
}

impl HostKeyObservation {
    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// OpenSSH-style SHA-256 fingerprint (base64 without padding).
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }
}

impl fmt::Debug for HostKeyObservation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostKeyObservation")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

pub enum SshTransportError {
    InvalidProfile(&'static str),
    Network,
    Handshake,
    KnownHostsUnavailable,
    HostKeyVerificationFailed,
    HostKeyTrustRequired(HostKeyObservation),
    HostKeyChanged { fingerprint: String },
    AuthenticationFailed,
    AgentUnavailable,
    InvalidCredentialEncoding,
    InvalidTimeout,
    GssapiUnavailable,
    ProxyJumpRequiresConnectionService,
}

impl fmt::Debug for SshTransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HostKeyTrustRequired(observation) => f
                .debug_tuple("HostKeyTrustRequired")
                .field(observation)
                .finish(),
            _ => fmt::Display::fmt(self, f),
        }
    }
}

impl fmt::Display for SshTransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProfile(reason) => write!(f, "invalid SSH profile: {reason}"),
            Self::Network => write!(f, "SSH network connection failed"),
            Self::Handshake => write!(f, "SSH protocol handshake failed"),
            Self::KnownHostsUnavailable => write!(f, "SSH known-hosts store is unavailable"),
            Self::HostKeyVerificationFailed => write!(f, "SSH host-key verification failed"),
            Self::HostKeyTrustRequired(observation) => write!(
                f,
                "SSH host key requires explicit approval: {}",
                observation.fingerprint
            ),
            Self::HostKeyChanged { fingerprint } => {
                write!(
                    f,
                    "SSH host key changed; presented fingerprint: {fingerprint}"
                )
            }
            Self::AgentUnavailable => write!(f, "SSH key authentication failed. Check the username and IdentityFile, load the key with ssh-add or choose Password / Private key in Authentication."),
            Self::AuthenticationFailed => write!(f, "SSH authentication failed"),
            Self::InvalidCredentialEncoding => {
                write!(f, "SSH credentials must contain valid UTF-8 text")
            }
            Self::GssapiUnavailable => {
                write!(f, "Kerberos authentication is unavailable on this platform")
            }
            Self::InvalidTimeout => write!(f, "SSH timeouts must be greater than zero"),
            Self::ProxyJumpRequiresConnectionService => write!(
                f,
                "SSH profile uses ProxyJump; connect it through the core connection service"
            ),
        }
    }
}

impl std::error::Error for SshTransportError {}

/// Application-owned path for OpenSSH-format host pins.
#[derive(Debug, Clone)]
pub struct KnownHostsStore {
    path: PathBuf,
}

impl KnownHostsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Persist a previously observed key after the user has explicitly approved it.
    /// A key that conflicts with an existing pin cannot be replaced through this API.
    pub fn trust(&self, observation: HostKeyObservation) -> Result<(), SshTransportError> {
        let session = Session::new().map_err(|_| SshTransportError::KnownHostsUnavailable)?;
        let mut known_hosts = session
            .known_hosts()
            .map_err(|_| SshTransportError::KnownHostsUnavailable)?;
        read_known_hosts(&mut known_hosts, &self.path)?;

        match known_hosts.check_port(&observation.host, observation.port, &observation.key) {
            CheckResult::Match => return Ok(()),
            CheckResult::Mismatch => {
                return Err(SshTransportError::HostKeyChanged {
                    fingerprint: observation.fingerprint,
                });
            }
            CheckResult::Failure => return Err(SshTransportError::KnownHostsUnavailable),
            CheckResult::NotFound => {}
        }

        let host_entry = known_hosts_entry(&observation.host, observation.port);
        known_hosts
            .add(
                &host_entry,
                &observation.key,
                "Eiksy",
                observation.key_type.into(),
            )
            .map_err(|_| SshTransportError::KnownHostsUnavailable)?;

        let parent = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|_| SshTransportError::KnownHostsUnavailable)?;
        set_private_directory_permissions(parent)?;
        known_hosts
            .write_file(&self.path, KnownHostFileKind::OpenSSH)
            .map_err(|_| SshTransportError::KnownHostsUnavailable)?;
        set_private_file_permissions(&self.path)?;
        Ok(())
    }

    fn verify(&self, session: &Session, host: &str, port: u16) -> Result<(), SshTransportError> {
        let (key, key_type) = session
            .host_key()
            .ok_or(SshTransportError::HostKeyVerificationFailed)?;
        self.verify_key(host, port, key, key_type, fingerprint(session)?)
    }

    pub(crate) fn verify_key(
        &self,
        host: &str,
        port: u16,
        key: &[u8],
        key_type: HostKeyType,
        fingerprint: String,
    ) -> Result<(), SshTransportError> {
        let session = Session::new().map_err(|_| SshTransportError::KnownHostsUnavailable)?;
        let mut known_hosts = session
            .known_hosts()
            .map_err(|_| SshTransportError::KnownHostsUnavailable)?;
        read_known_hosts(&mut known_hosts, &self.path)?;

        match known_hosts.check_port(host, port, key) {
            CheckResult::Match => Ok(()),
            CheckResult::Mismatch => Err(SshTransportError::HostKeyChanged { fingerprint }),
            CheckResult::Failure => Err(SshTransportError::KnownHostsUnavailable),
            CheckResult::NotFound => {
                let observation = HostKeyObservation {
                    host: host.to_owned(),
                    port,
                    key: key.to_vec(),
                    key_type,
                    fingerprint,
                };
                Err(SshTransportError::HostKeyTrustRequired(observation))
            }
        }
    }
}

fn read_known_hosts(
    known_hosts: &mut ssh2::KnownHosts,
    path: &Path,
) -> Result<(), SshTransportError> {
    if path.exists() {
        known_hosts
            .read_file(path, KnownHostFileKind::OpenSSH)
            .map_err(|_| SshTransportError::KnownHostsUnavailable)?;
    }
    Ok(())
}

fn known_hosts_entry(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_owned()
    } else {
        format!("[{host}]:{port}")
    }
}

fn fingerprint(session: &Session) -> Result<String, SshTransportError> {
    let digest = session
        .host_key_hash(HashType::Sha256)
        .ok_or(SshTransportError::HostKeyVerificationFailed)?;
    Ok(format!("SHA256:{}", STANDARD_NO_PAD.encode(digest)))
}

#[cfg(unix)]
fn set_private_directory_permissions(path: &Path) -> Result<(), SshTransportError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|_| SshTransportError::KnownHostsUnavailable)
}

#[cfg(not(unix))]
fn set_private_directory_permissions(_path: &Path) -> Result<(), SshTransportError> {
    Ok(())
}

#[cfg(unix)]
fn set_private_file_permissions(path: &Path) -> Result<(), SshTransportError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| SshTransportError::KnownHostsUnavailable)
}

#[cfg(not(unix))]
fn set_private_file_permissions(_path: &Path) -> Result<(), SshTransportError> {
    Ok(())
}

enum SessionBackend {
    Libssh2(Session),
    #[cfg(any(target_os = "linux", windows))]
    Gssapi(crate::ssh_gssapi::GssapiSession),
}

/// An authenticated SSH connection with its transport and upstream jump guards.
pub struct AuthenticatedSshSession {
    backend: SessionBackend,
    host: String,
    port: u16,
    // Keeping jump guards here keeps every upstream session alive for the final connection.
    tunnels: Vec<ProxyJumpTunnel>,
}

impl AuthenticatedSshSession {
    /// The legacy transport, if this connection uses libssh2.
    pub fn session(&self) -> Option<&Session> {
        match &self.backend {
            SessionBackend::Libssh2(session) => Some(session),
            #[cfg(any(target_os = "linux", windows))]
            SessionBackend::Gssapi(_) => None,
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(crate) fn gssapi(&self) -> Option<&crate::ssh_gssapi::GssapiSession> {
        match &self.backend {
            SessionBackend::Libssh2(_) => None,
            SessionBackend::Gssapi(session) => Some(session),
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub(crate) fn attach_tunnels(&mut self, tunnels: Vec<ProxyJumpTunnel>) {
        self.tunnels = tunnels;
    }
}

/// Blocking SSH transport used by the shared Rust core (CLI/TUI and Tauri).
pub struct SshTransport;

impl SshTransport {
    /// Connect and authenticate. Unknown host keys stop before credentials are used.
    pub fn connect(
        profile: &SessionProfile,
        authentication: &ResolvedSshAuthentication,
        known_hosts: &KnownHostsStore,
        connect_timeout: Duration,
        io_timeout: Duration,
    ) -> Result<AuthenticatedSshSession, SshTransportError> {
        validate_ssh_profile(profile).map_err(|error: SshAuthenticationError| match error {
            SshAuthenticationError::UnsupportedProtocol => {
                SshTransportError::InvalidProfile("protocol must be SSH")
            }
            SshAuthenticationError::InvalidProfile(reason) => {
                SshTransportError::InvalidProfile(reason)
            }
            SshAuthenticationError::Storage(_) => {
                SshTransportError::InvalidProfile("credentials were not resolved")
            }
        })?;
        validate_authentication_mode(profile.authentication_method, authentication)?;
        if profile
            .options
            .get("ssh.proxy_jump")
            .is_some_and(|jump| !jump.trim().is_empty() && !jump.eq_ignore_ascii_case("none"))
        {
            return Err(SshTransportError::ProxyJumpRequiresConnectionService);
        }
        if profile.host.trim().is_empty() || profile.username.trim().is_empty() || profile.port == 0
        {
            return Err(SshTransportError::InvalidProfile(
                "host, username and port are required",
            ));
        }
        if connect_timeout.is_zero() || io_timeout.is_zero() {
            return Err(SshTransportError::InvalidTimeout);
        }

        let host = profile.host.trim_start_matches('[').trim_end_matches(']');
        let address = if host.contains(':') {
            format!("[{host}]:{}", profile.port)
        } else {
            format!("{host}:{}", profile.port)
        };
        let addresses = address
            .to_socket_addrs()
            .map_err(|_| SshTransportError::Network)?;
        let mut stream = None;
        for address in addresses {
            if let Ok(socket) = TcpStream::connect_timeout(&address, connect_timeout) {
                stream = Some(socket);
                break;
            }
        }
        let stream = stream.ok_or(SshTransportError::Network)?;
        Self::connect_over_stream(profile, authentication, known_hosts, stream, io_timeout)
    }

    /// Complete an SSH handshake over an already-connected TCP stream.
    /// Used by the ProxyJump core service for loopback forwarding sockets.
    pub(crate) fn connect_over_stream(
        profile: &SessionProfile,
        authentication: &ResolvedSshAuthentication,
        known_hosts: &KnownHostsStore,
        stream: TcpStream,
        io_timeout: Duration,
    ) -> Result<AuthenticatedSshSession, SshTransportError> {
        validate_ssh_profile(profile).map_err(|error: SshAuthenticationError| match error {
            SshAuthenticationError::UnsupportedProtocol => {
                SshTransportError::InvalidProfile("protocol must be SSH")
            }
            SshAuthenticationError::InvalidProfile(reason) => {
                SshTransportError::InvalidProfile(reason)
            }
            SshAuthenticationError::Storage(_) => {
                SshTransportError::InvalidProfile("credentials were not resolved")
            }
        })?;
        validate_authentication_mode(profile.authentication_method, authentication)?;
        if profile.host.trim().is_empty() || profile.username.trim().is_empty() || profile.port == 0
        {
            return Err(SshTransportError::InvalidProfile(
                "host, username and port are required",
            ));
        }
        if io_timeout.is_zero() {
            return Err(SshTransportError::InvalidTimeout);
        }

        let host = profile.host.trim_start_matches('[').trim_end_matches(']');
        if matches!(authentication, ResolvedSshAuthentication::Gssapi) {
            #[cfg(any(target_os = "linux", windows))]
            {
                let session = crate::ssh_gssapi::GssapiSession::connect(
                    stream,
                    host,
                    profile.port,
                    &profile.username,
                    known_hosts,
                    io_timeout,
                )?;
                return Ok(AuthenticatedSshSession {
                    backend: SessionBackend::Gssapi(session),
                    host: host.to_owned(),
                    port: profile.port,
                    tunnels: Vec::new(),
                });
            }
            #[cfg(not(any(target_os = "linux", windows)))]
            return Err(SshTransportError::GssapiUnavailable);
        }
        stream
            .set_read_timeout(Some(io_timeout))
            .and_then(|_| stream.set_write_timeout(Some(io_timeout)))
            .and_then(|_| stream.set_nodelay(true))
            .map_err(|_| SshTransportError::Network)?;

        let mut session = Session::new().map_err(|_| SshTransportError::Handshake)?;
        session.set_timeout(io_timeout.as_millis().min(u32::MAX as u128) as u32);
        session.set_tcp_stream(stream);
        session
            .handshake()
            .map_err(|_| SshTransportError::Handshake)?;

        // Verify each destination's own host key before using its credentials.
        known_hosts.verify(&session, host, profile.port)?;
        authenticate(&session, profile, authentication)?;
        if !session.authenticated() {
            return Err(SshTransportError::AuthenticationFailed);
        }

        Ok(AuthenticatedSshSession {
            backend: SessionBackend::Libssh2(session),
            host: host.to_owned(),
            port: profile.port,
            tunnels: Vec::new(),
        })
    }
}

fn validate_authentication_mode(
    method: SshAuthenticationMethod,
    authentication: &ResolvedSshAuthentication,
) -> Result<(), SshTransportError> {
    if method == SshAuthenticationMethod::Gssapi
        && matches!(authentication, ResolvedSshAuthentication::Gssapi)
    {
        return if cfg!(any(target_os = "linux", windows)) {
            Ok(())
        } else {
            Err(SshTransportError::GssapiUnavailable)
        };
    }
    let matches = matches!(
        (method, authentication),
        (
            SshAuthenticationMethod::Agent,
            ResolvedSshAuthentication::Agent
        ) | (
            SshAuthenticationMethod::Password,
            ResolvedSshAuthentication::Password { .. }
        ) | (
            SshAuthenticationMethod::PrivateKey,
            ResolvedSshAuthentication::PrivateKey { .. }
                | ResolvedSshAuthentication::IdentityFile { .. }
        )
    );
    if matches {
        Ok(())
    } else {
        Err(SshTransportError::InvalidProfile(
            "resolved credentials do not match the profile authentication method",
        ))
    }
}

fn identity_paths(profile: &SessionProfile, home: &Path) -> Vec<PathBuf> {
    use crate::ssh_profiles::{AUTH_OVERRIDE, CONFIG_MANAGED_OPTION};
    if profile.authentication_method != SshAuthenticationMethod::PrivateKey
        && (!profile.options.contains_key(CONFIG_MANAGED_OPTION)
            || profile.options.contains_key(AUTH_OVERRIDE)
            || profile.options.contains_key("ssh.identity_file.0"))
    {
        return Vec::new();
    }
    let mut files = Vec::new();
    for index in 0..32 {
        let Some(raw) = profile.options.get(&format!("ssh.identity_file.{index}")) else {
            break;
        };
        if raw.eq_ignore_ascii_case("none") {
            continue;
        }
        let expanded = raw
            .replace("%d", &home.to_string_lossy())
            .replace("%h", &profile.host)
            .replace("%r", &profile.username)
            .replace("%p", &profile.port.to_string())
            .replace("%n", &profile.id);
        let path = Path::new(&expanded);
        if let Ok(rest) = path.strip_prefix("~") {
            files.push(home.join(rest));
        } else if path.is_absolute() {
            files.push(path.to_owned());
        }
    }
    if !profile.options.contains_key("ssh.identity_file.0")
        && !profile.options.contains_key("ssh.no_default_keys")
    {
        for name in ["id_ed25519", "id_ecdsa", "id_rsa"] {
            files.push(home.join(".ssh").join(name));
        }
    }
    files
}

// Called only after host key verification. Never copy key file contents to the workspace.
fn authenticate_keys(
    session: &Session,
    passphrase: Option<&str>,
    profile: &SessionProfile,
) -> Result<(), SshTransportError> {
    let paths = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|home| identity_paths(profile, Path::new(&home)))
        .unwrap_or_default();
    let username = &profile.username;
    for path in paths {
        if path.is_file()
            && session
                .userauth_pubkey_file(username, None, &path, passphrase)
                .is_ok()
        {
            return Ok(());
        }
    }
    if profile.options.contains_key("ssh.identities_only")
        && !profile
            .options
            .contains_key(crate::ssh_profiles::AUTH_OVERRIDE)
    {
        return Err(SshTransportError::AgentUnavailable);
    }
    if let Ok(mut agent) = session.agent() {
        if agent
            .connect()
            .and_then(|_| agent.list_identities())
            .is_ok()
        {
            for identity in agent.identities().unwrap_or_default() {
                if agent.userauth(username, &identity).is_ok() {
                    return Ok(());
                }
            }
        }
    }
    Err(SshTransportError::AgentUnavailable)
}

fn authenticate(
    session: &Session,
    profile: &SessionProfile,
    authentication: &ResolvedSshAuthentication,
) -> Result<(), SshTransportError> {
    let username = &profile.username;
    match authentication {
        ResolvedSshAuthentication::Gssapi => {
            return Err(SshTransportError::GssapiUnavailable);
        }
        ResolvedSshAuthentication::Agent | ResolvedSshAuthentication::IdentityFile { .. } => {
            let passphrase = authentication
                .private_key_passphrase_bytes()
                .map(str::from_utf8)
                .transpose()
                .map_err(|_| SshTransportError::InvalidCredentialEncoding)?;
            return authenticate_keys(session, passphrase, profile);
        }
        ResolvedSshAuthentication::Password { .. } => {
            let password = authentication
                .password_bytes()
                .ok_or(SshTransportError::AuthenticationFailed)?;
            let password = str::from_utf8(password)
                .map_err(|_| SshTransportError::InvalidCredentialEncoding)?;
            session.userauth_password(username, password)
        }
        ResolvedSshAuthentication::PrivateKey { .. } => {
            let private_key = authentication
                .private_key_bytes()
                .ok_or(SshTransportError::AuthenticationFailed)?;
            let private_key = str::from_utf8(private_key)
                .map_err(|_| SshTransportError::InvalidCredentialEncoding)?;
            let passphrase = authentication
                .private_key_passphrase_bytes()
                .map(str::from_utf8)
                .transpose()
                .map_err(|_| SshTransportError::InvalidCredentialEncoding)?;
            session.userauth_pubkey_memory(username, None, private_key, passphrase)
        }
    }
    .map_err(|_| SshTransportError::AuthenticationFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_default_ports_use_openssh_host_entry_syntax() {
        assert_eq!(known_hosts_entry("example.net", 22), "example.net");
        assert_eq!(known_hosts_entry("example.net", 2222), "[example.net]:2222");
        assert_eq!(known_hosts_entry("2001:db8::1", 2222), "[2001:db8::1]:2222");
    }

    #[test]
    fn host_fingerprint_uses_openssh_sha256_prefix() {
        let encoded = STANDARD_NO_PAD.encode([0_u8; 32]);
        assert_eq!(format!("SHA256:{encoded}").len(), 50);
        assert!(encoded.ends_with("AAAA"));
    }

    #[test]
    fn resolved_credentials_must_match_the_profile_method() {
        assert!(validate_authentication_mode(
            SshAuthenticationMethod::Agent,
            &ResolvedSshAuthentication::Agent
        )
        .is_ok());
        assert!(validate_authentication_mode(
            SshAuthenticationMethod::Password,
            &ResolvedSshAuthentication::Agent
        )
        .is_err());
    }

    #[test]
    fn transport_errors_never_include_credentials() {
        let error = SshTransportError::AuthenticationFailed;
        assert_eq!(error.to_string(), "SSH authentication failed");
    }
}

#[test]
fn imported_identities_follow_config_order_and_explicit_overrides() {
    let mut p = crate::ssh_profiles::import_openssh_profiles(
        "Host demo\n IdentityFile ~/.ssh/%n\n IdentityFile ~/.ssh/second",
    )
    .remove(0);
    let home = Path::new("home");
    assert_eq!(
        identity_paths(&p, home),
        vec![home.join(".ssh/demo"), home.join(".ssh/second")]
    );
    p.options
        .insert(crate::ssh_profiles::AUTH_OVERRIDE.into(), "true".into());
    p.authentication_method = SshAuthenticationMethod::Agent;
    assert!(identity_paths(&p, home).is_empty());
}

#[test]
fn disabled_identity_files_do_not_load_default_keys() {
    let p = crate::ssh_profiles::import_openssh_profiles(
        "Host box\n IdentityFile none\n IdentitiesOnly yes",
    )
    .remove(0);
    assert!(identity_paths(&p, Path::new("home")).is_empty());
    assert!(p.options.contains_key("ssh.identities_only"));
}
