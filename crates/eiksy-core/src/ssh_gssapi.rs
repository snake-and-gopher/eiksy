//! Native RFC 4462 transport using the operating system's Kerberos credentials.

use crate::ssh_transport::{KnownHostsStore, SshTransportError};
use base64::{engine::general_purpose::STANDARD, Engine as _};
#[cfg(target_os = "linux")]
use eiksy_gssapi_spike::LinuxGssapiProvider as NativeGssapiProvider;
use eiksy_gssapi_spike::RusshGssapiAuthenticator;
#[cfg(windows)]
use eiksy_gssapi_spike::WindowsGssapiProvider as NativeGssapiProvider;
use russh::{
    client::{self, Handler},
    keys::{HashAlg, PublicKeyOrCertificate},
    Channel, ChannelMsg,
};
use ssh2::HostKeyType;
use std::{
    net::TcpStream,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{runtime::Runtime, time::timeout};

pub(crate) struct VerifiedHostKey {
    known_hosts: KnownHostsStore,
    host: String,
    port: u16,
    rejection: Arc<Mutex<Option<SshTransportError>>>,
}

impl Handler for VerifiedHostKey {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        match verify_key(&self.known_hosts, &self.host, self.port, server_key) {
            Ok(()) => Ok(true),
            Err(error) => {
                if let Ok(mut rejection) = self.rejection.lock() {
                    *rejection = Some(error);
                }
                Ok(false)
            }
        }
    }
}

fn verify_key(
    known_hosts: &KnownHostsStore,
    host: &str,
    port: u16,
    server_key: &PublicKeyOrCertificate,
) -> Result<(), SshTransportError> {
    // Certificate authorities are not part of Eiksy's pinned raw-key model.
    if server_key.certificate().is_some() {
        return Err(SshTransportError::HostKeyVerificationFailed);
    }
    let public_key = server_key.public_key();
    let encoded = public_key
        .to_openssh()
        .map_err(|_| SshTransportError::HostKeyVerificationFailed)?;
    let mut fields = encoded.split_whitespace();
    let key_type = match fields.next() {
        Some("ssh-rsa") => HostKeyType::Rsa,
        Some("ssh-dss") => HostKeyType::Dss,
        Some("ecdsa-sha2-nistp256") => HostKeyType::Ecdsa256,
        Some("ecdsa-sha2-nistp384") => HostKeyType::Ecdsa384,
        Some("ecdsa-sha2-nistp521") => HostKeyType::Ecdsa521,
        Some("ssh-ed25519") => HostKeyType::Ed255219,
        _ => return Err(SshTransportError::HostKeyVerificationFailed),
    };
    let key = STANDARD
        .decode(
            fields
                .next()
                .ok_or(SshTransportError::HostKeyVerificationFailed)?,
        )
        .map_err(|_| SshTransportError::HostKeyVerificationFailed)?;
    known_hosts.verify_key(
        host,
        port,
        &key,
        key_type,
        public_key.fingerprint(HashAlg::Sha256).to_string(),
    )
}

/// The async SSH session remains owned by the core worker, not the TUI.
pub(crate) struct GssapiSession {
    pub(crate) handle: Arc<client::Handle<VerifiedHostKey>>,
    pub(crate) runtime: Arc<Runtime>,
    pub(crate) io_timeout: Duration,
}

impl GssapiSession {
    pub(crate) fn connect(
        stream: TcpStream,
        host: &str,
        port: u16,
        username: &str,
        known_hosts: &KnownHostsStore,
        io_timeout: Duration,
    ) -> Result<Self, SshTransportError> {
        stream
            .set_nonblocking(true)
            .map_err(|_| SshTransportError::Network)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|_| SshTransportError::Handshake)?;
        let rejection = Arc::new(Mutex::new(None));
        let handler = VerifiedHostKey {
            known_hosts: known_hosts.clone(),
            host: host.to_owned(),
            port,
            rejection: Arc::clone(&rejection),
        };
        let result = runtime.block_on(async {
            let stream = tokio::net::TcpStream::from_std(stream)
                .map_err(|_| SshTransportError::Network)?;
            let config = Arc::new(client::Config::default());
            let mut handle = match timeout(
                io_timeout,
                client::connect_stream(config, stream, handler),
            )
            .await
            {
                Ok(Ok(handle)) => handle,
                _ => {
                    return Err(rejection
                        .lock()
                        .ok()
                        .and_then(|mut error| error.take())
                        .unwrap_or(SshTransportError::Handshake));
                }
            };

            // Do not acquire Kerberos credentials until the server key is pinned.
            let provider = NativeGssapiProvider::new(host)
                .map_err(|_| SshTransportError::AuthenticationFailed)?;
            let mechanisms = NativeGssapiProvider::offered_mechanisms();
            let mut authenticator = RusshGssapiAuthenticator::new(provider, mechanisms.clone())
                .map_err(|_| SshTransportError::AuthenticationFailed)?;
            let result = timeout(
                io_timeout,
                handle.authenticate_gssapi_with_mic(username, mechanisms, &mut authenticator),
            )
            .await
            .map_err(|_| SshTransportError::AuthenticationFailed)?
            .map_err(|_| SshTransportError::AuthenticationFailed)?;
            if !result.success() {
                return Err(SshTransportError::AuthenticationFailed);
            }
            Ok(handle)
        });
        match result {
            Ok(handle) => Ok(Self {
                handle: Arc::new(handle),
                runtime: Arc::new(runtime),
                io_timeout,
            }),
            Err(error) => {
                // A native GSS call can outlive a cancelled authentication future.
                runtime.shutdown_background();
                Err(error)
            }
        }
    }
}

/// Wait for the server's explicit acceptance of a PTY/shell/subsystem request.
pub(crate) async fn channel_request_succeeded(
    channel: &mut Channel<client::Msg>,
    duration: Duration,
) -> bool {
    timeout(duration, async {
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => return true,
                Some(ChannelMsg::WindowAdjusted { .. }) => continue,
                _ => return false,
            }
        }
    })
    .await
    .unwrap_or(false)
}
