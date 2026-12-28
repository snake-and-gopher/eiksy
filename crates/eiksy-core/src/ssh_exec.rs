//! Bounded non-interactive execution over an authenticated transport.
use crate::ssh_transport::AuthenticatedSshSession;
use std::{
    io::{self, Read},
    time::{Duration, Instant},
};

const MAX_OUTPUT: usize = 32 * 1024;

#[derive(Debug, Clone, serde::Serialize)]
pub struct CommandResult {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
}
pub(crate) fn append_bounded(dest: &mut Vec<u8>, bytes: &[u8]) -> bool {
    let fit = (MAX_OUTPUT.saturating_sub(dest.len())).min(bytes.len());
    dest.extend_from_slice(&bytes[..fit]);
    fit != bytes.len()
}

fn result(status: Option<i32>, stdout: Vec<u8>, stderr: Vec<u8>, truncated: bool) -> CommandResult {
    CommandResult {
        status,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        truncated,
    }
}

/// Callers must first validate and approve the exact command and target.
pub(crate) fn execute(
    connection: &AuthenticatedSshSession,
    command: &str,
    timeout: Duration,
) -> io::Result<CommandResult> {
    #[cfg(any(target_os = "linux", windows))]
    if let Some(session) = connection.gssapi() {
        use russh::ChannelMsg;
        return session.runtime.block_on(async {
            tokio::time::timeout(timeout, async {
                let mut channel = session
                    .handle
                    .channel_open_session()
                    .await
                    .map_err(|_| io::Error::other("SSH command channel failed"))?;
                channel
                    .exec(true, command)
                    .await
                    .map_err(|_| io::Error::other("SSH command rejected"))?;
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                let mut status = None;
                let mut truncated = false;
                while let Some(message) = channel.wait().await {
                    match message {
                        ChannelMsg::Data { data } => {
                            truncated |= append_bounded(&mut stdout, &data)
                        }
                        ChannelMsg::ExtendedData { data, .. } => {
                            truncated |= append_bounded(&mut stderr, &data)
                        }
                        ChannelMsg::ExitStatus { exit_status } => {
                            status = i32::try_from(exit_status).ok()
                        }
                        ChannelMsg::Failure => {
                            return Err(io::Error::other("SSH command rejected"))
                        }
                        ChannelMsg::Close => break,
                        _ => {}
                    }
                }
                let _ = channel.close().await;
                Ok(result(status, stdout, stderr, truncated))
            })
            .await
            .map_err(|_| io::Error::other("SSH command timed out; remote state may be unknown"))?
        });
    }
    let session = connection
        .session()
        .ok_or_else(|| io::Error::other("SSH connection unavailable"))?;
    let mut channel = session
        .channel_session()
        .map_err(|_| io::Error::other("SSH command channel failed"))?;
    channel
        .exec(command)
        .map_err(|_| io::Error::other("SSH command rejected"))?;
    channel
        .send_eof()
        .map_err(|_| io::Error::other("SSH stdin close failed"))?;
    // Own this fresh connection exclusively: restore blocking mode on every exit.
    session.set_blocking(false);
    let res = (|| {
        let deadline = Instant::now() + timeout;
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut truncated = false;
        let mut buffer = [0; 8192];
        loop {
            let mut progress = false;
            for (stream, dest) in [(0, &mut stdout), (1, &mut stderr)] {
                match channel.stream(stream).read(&mut buffer) {
                    Ok(n) if n > 0 => {
                        truncated |= append_bounded(dest, &buffer[..n]);
                        progress = true;
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                    Err(_) => return Err(io::Error::other("SSH command read failed")),
                }
            }
            if channel.eof() && !progress {
                break;
            }
            if Instant::now() >= deadline {
                return Err(io::Error::other(
                    "SSH command timed out; remote state may be unknown",
                ));
            }
            if !progress {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        Ok(result(
            channel.exit_status().ok(),
            stdout,
            stderr,
            truncated,
        ))
    })();
    session.set_blocking(true);
    let _ = channel.close();
    res
}

/// Read a bounded log snapshot requested directly by the operator.
/// No path or shell fragment is interpolated from the webview.
pub fn read_system_log(
    connection: &AuthenticatedSshSession,
    source: &str,
) -> io::Result<CommandResult> {
    let command = match source {
        "syslog" => "tail -c 32000 /var/log/syslog",
        "messages" => "tail -c 32000 /var/log/messages",
        "journal" => "journalctl --no-pager -n 150 -o short-iso",
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unknown log source",
            ))
        }
    };
    execute(connection, command, Duration::from_secs(10))
}
