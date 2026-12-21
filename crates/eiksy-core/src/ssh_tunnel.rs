//! Local TCP bridge for one authenticated SSH ProxyJump hop.
//!
//! Each hop owns its upstream SSH session on a dedicated worker. The next SSH
//! handshake connects to a loopback listener; the worker forwards bytes through
//! an SSH direct-tcpip channel without exposing the upstream socket to the UI.

use crate::ssh_transport::AuthenticatedSshSession;
use std::{
    io::{ErrorKind, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const BUFFER_LIMIT: usize = 256 * 1024;
const BUFFER_SIZE: usize = 16 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyJumpTunnelError {
    InvalidTimeout,
    Listener,
    Worker,
    Connect,
    ForwardChannel,
    Forwarding,
}

impl std::fmt::Display for ProxyJumpTunnelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::InvalidTimeout => "ProxyJump timeouts must be greater than zero",
            Self::Listener => "ProxyJump local forwarding listener failed",
            Self::Worker => "ProxyJump forwarding worker failed",
            Self::Connect => "ProxyJump local forwarding connection failed",
            Self::ForwardChannel => "ProxyJump remote forwarding channel failed",
            Self::Forwarding => "ProxyJump forwarding stream failed",
        };
        f.write_str(message)
    }
}

impl std::error::Error for ProxyJumpTunnelError {}

/// Owns the forwarding worker and the upstream authenticated session.
pub struct ProxyJumpTunnel {
    shutdown: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl ProxyJumpTunnel {
    /// Start forwarding to the next hop and return its local TCP endpoint.
    ///
    /// The upstream SSH session is moved into the worker and remains alive for
    /// the lifetime of this guard. The returned stream is intended only for the
    /// next SSH handshake.
    pub fn open(
        upstream: AuthenticatedSshSession,
        destination_host: &str,
        destination_port: u16,
        connect_timeout: Duration,
        io_timeout: Duration,
    ) -> Result<(TcpStream, Self), ProxyJumpTunnelError> {
        if connect_timeout.is_zero() || io_timeout.is_zero() || destination_port == 0 {
            return Err(ProxyJumpTunnelError::InvalidTimeout);
        }

        let listener =
            TcpListener::bind(("127.0.0.1", 0)).map_err(|_| ProxyJumpTunnelError::Listener)?;
        listener
            .set_nonblocking(true)
            .map_err(|_| ProxyJumpTunnelError::Listener)?;
        let address = listener
            .local_addr()
            .map_err(|_| ProxyJumpTunnelError::Listener)?;

        // Claim the loopback endpoint before starting the accept worker. This
        // prevents another local process from winning the first connection.
        let stream = connect_loopback(address, connect_timeout)?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_shutdown = Arc::clone(&shutdown);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let host = destination_host.to_owned();

        let worker = thread::Builder::new()
            .name("eiksy-proxyjump".to_owned())
            .spawn(move || {
                run_tunnel(
                    upstream,
                    listener,
                    &host,
                    destination_port,
                    io_timeout,
                    worker_shutdown,
                    ready_tx,
                );
            })
            .map_err(|_| ProxyJumpTunnelError::Worker)?;

        let guard = Self {
            shutdown,
            worker: Some(worker),
        };

        match ready_rx.recv_timeout(connect_timeout) {
            Ok(Ok(())) => Ok((stream, guard)),
            Ok(Err(error)) => {
                drop(guard);
                Err(error)
            }
            Err(_) => {
                drop(guard);
                Err(ProxyJumpTunnelError::ForwardChannel)
            }
        }
    }
}

impl Drop for ProxyJumpTunnel {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn connect_loopback(
    address: SocketAddr,
    timeout: Duration,
) -> Result<TcpStream, ProxyJumpTunnelError> {
    let deadline = Instant::now() + timeout;
    loop {
        match TcpStream::connect(address) {
            Ok(stream) => {
                stream
                    .set_nodelay(true)
                    .map_err(|_| ProxyJumpTunnelError::Connect)?;
                return Ok(stream);
            }
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => {
                if Instant::now() >= deadline {
                    return Err(ProxyJumpTunnelError::Connect);
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(_) => return Err(ProxyJumpTunnelError::Connect),
        }
    }
}

fn run_tunnel(
    upstream: AuthenticatedSshSession,
    listener: TcpListener,
    destination_host: &str,
    destination_port: u16,
    io_timeout: Duration,
    shutdown: Arc<AtomicBool>,
    ready: mpsc::SyncSender<Result<(), ProxyJumpTunnelError>>,
) {
    let local = loop {
        if shutdown.load(Ordering::Acquire) {
            let _ = ready.send(Err(ProxyJumpTunnelError::Worker));
            return;
        }
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::sleep(POLL_INTERVAL);
            }
            Err(_) => {
                let _ = ready.send(Err(ProxyJumpTunnelError::Listener));
                return;
            }
        }
    };

    forward_tcp(
        upstream,
        local,
        destination_host,
        destination_port,
        io_timeout,
        shutdown,
        |result| ready.send(result).is_ok(),
    );
}

/// Serve a connected local socket over a verified SSH connection. Notify the
/// caller only once the remote direct-tcpip channel has actually opened.
pub fn forward_tcp(
    upstream: AuthenticatedSshSession,
    local: TcpStream,
    destination_host: &str,
    destination_port: u16,
    io_timeout: Duration,
    shutdown: Arc<AtomicBool>,
    ready: impl FnOnce(Result<(), ProxyJumpTunnelError>) -> bool,
) {
    #[cfg(any(target_os = "linux", windows))]
    if let Some(session) = upstream.gssapi() {
        run_gssapi_tunnel(
            session,
            local,
            destination_host,
            destination_port,
            io_timeout,
            shutdown,
            ready,
        );
        return;
    }

    let Some(session) = upstream.session() else {
        ready(Err(ProxyJumpTunnelError::ForwardChannel));
        return;
    };
    session.set_timeout(io_timeout.as_millis().min(u32::MAX as u128) as u32);
    let mut channel = match session.channel_direct_tcpip(destination_host, destination_port, None) {
        Ok(channel) => channel,
        Err(_) => {
            ready(Err(ProxyJumpTunnelError::ForwardChannel));
            return;
        }
    };
    session.set_blocking(false);

    let mut local = local;
    if local.set_nonblocking(true).is_err() {
        ready(Err(ProxyJumpTunnelError::Forwarding));
        return;
    }
    if !ready(Ok(())) {
        return;
    }

    let mut to_channel = Vec::new();
    let mut to_local = Vec::new();
    let mut buffer = [0_u8; BUFFER_SIZE];
    let mut local_eof = false;
    let mut channel_eof = false;
    let mut channel_eof_sent = false;
    let mut local_write_closed = false;

    while !shutdown.load(Ordering::Acquire) {
        let mut progressed = false;

        if !local_eof && to_channel.len() < BUFFER_LIMIT {
            match local.read(&mut buffer) {
                Ok(0) => local_eof = true,
                Ok(read) => {
                    to_channel.extend_from_slice(&buffer[..read]);
                    progressed = true;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }

        if !to_channel.is_empty() {
            match channel.write(&to_channel) {
                Ok(0) => {}
                Ok(written) => {
                    to_channel.drain(..written);
                    progressed = true;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }

        if local_eof && to_channel.is_empty() && !channel_eof_sent {
            if channel.send_eof().is_ok() {
                channel_eof_sent = true;
                progressed = true;
            }
        }

        if !channel_eof && to_local.len() < BUFFER_LIMIT {
            match channel.read(&mut buffer) {
                Ok(0) if channel.eof() => {
                    channel_eof = true;
                    progressed = true;
                }
                Ok(0) => {}
                Ok(read) => {
                    to_local.extend_from_slice(&buffer[..read]);
                    progressed = true;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }

        if !to_local.is_empty() {
            match local.write(&to_local) {
                Ok(0) => {}
                Ok(written) => {
                    to_local.drain(..written);
                    progressed = true;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }

        if channel_eof && to_local.is_empty() && !local_write_closed {
            let _ = local.shutdown(Shutdown::Write);
            local_write_closed = true;
            progressed = true;
        }

        if local_eof && channel_eof && to_channel.is_empty() && to_local.is_empty() {
            break;
        }
        if !progressed {
            thread::sleep(POLL_INTERVAL);
        }
    }

    session.set_blocking(true);
    session.set_timeout(1_000);
    let _ = channel.close();
    let _ = local.shutdown(Shutdown::Both);
}

#[cfg(any(target_os = "linux", windows))]
fn run_gssapi_tunnel(
    session: &crate::ssh_gssapi::GssapiSession,
    local: TcpStream,
    destination_host: &str,
    destination_port: u16,
    io_timeout: Duration,
    shutdown: Arc<AtomicBool>,
    ready: impl FnOnce(Result<(), ProxyJumpTunnelError>) -> bool,
) {
    use tokio::time::{sleep, timeout};

    session.runtime.block_on(async {
        let channel = match timeout(
            io_timeout,
            session.handle.channel_open_direct_tcpip(
                destination_host,
                u32::from(destination_port),
                "127.0.0.1",
                0,
            ),
        )
        .await
        {
            Ok(Ok(channel)) => channel,
            _ => {
                ready(Err(ProxyJumpTunnelError::ForwardChannel));
                return;
            }
        };
        if local.set_nonblocking(true).is_err() {
            ready(Err(ProxyJumpTunnelError::Forwarding));
            return;
        }
        let mut local = match tokio::net::TcpStream::from_std(local) {
            Ok(stream) => stream,
            Err(_) => {
                ready(Err(ProxyJumpTunnelError::Forwarding));
                return;
            }
        };
        if !ready(Ok(())) {
            return;
        }
        let mut remote = channel.into_stream();
        tokio::select! {
            _ = tokio::io::copy_bidirectional(&mut local, &mut remote) => {}
            _ = async {
                while !shutdown.load(Ordering::Acquire) {
                    sleep(POLL_INTERVAL).await;
                }
            } => {}
        }
    });
}
