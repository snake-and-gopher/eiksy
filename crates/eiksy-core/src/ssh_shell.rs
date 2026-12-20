//! Interactive SSH shell worker. All libssh2 calls stay off the UI thread.

use crate::ssh_transport::AuthenticatedSshSession;
use std::{
    io::{ErrorKind, Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const MAX_INPUT_CHUNK: usize = 64 * 1024;
const READ_BUFFER_SIZE: usize = 16 * 1024;
const COMMAND_QUEUE_CAPACITY: usize = 128;
const EVENT_QUEUE_CAPACITY: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSize {
    pub columns: u32,
    pub rows: u32,
}

impl TerminalSize {
    pub fn validate(self) -> Result<Self, SshShellError> {
        if !(1..=u16::MAX as u32).contains(&self.columns)
            || !(1..=u16::MAX as u32).contains(&self.rows)
        {
            return Err(SshShellError::InvalidTerminalSize);
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshShellError {
    InvalidTerminalSize,
    ChannelOpen,
    PtyRequest,
    ShellStart,
    InputTooLarge,
    InputClosed,
    CommandQueueFull,
    Transport,
    WorkerPanicked,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SshShellEvent {
    Started,
    Output(Vec<u8>),
    /// One or more output chunks were dropped because the bounded event queue was full.
    OutputTruncated,
    Exited {
        status: Option<i32>,
    },
    Failed(SshShellError),
}

enum Command {
    Input(Vec<u8>),
    Resize(TerminalSize),
}

/// A handle to a shell running on its own worker thread.
pub struct SshShellHandle {
    commands: SyncSender<Command>,
    events: Receiver<SshShellEvent>,
    shutdown: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SshShellHandle {
    pub fn start(
        connection: AuthenticatedSshSession,
        terminal_size: TerminalSize,
    ) -> Result<Self, SshShellError> {
        let terminal_size = terminal_size.validate()?;
        let (command_tx, command_rx) = mpsc::sync_channel(COMMAND_QUEUE_CAPACITY);
        let (event_tx, event_rx) = mpsc::sync_channel(EVENT_QUEUE_CAPACITY);
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_shutdown = shutdown.clone();
        let worker = thread::Builder::new()
            .name("eiksy-ssh-shell".into())
            .spawn(move || {
                run_shell(
                    connection,
                    terminal_size,
                    command_rx,
                    event_tx,
                    worker_shutdown,
                )
            })
            .map_err(|_| SshShellError::Transport)?;

        Ok(Self {
            commands: command_tx,
            events: event_rx,
            shutdown,
            worker: Some(worker),
        })
    }

    /// Queue terminal input. Large writes and a full command queue are rejected.
    pub fn send_input(&self, bytes: &[u8]) -> Result<(), SshShellError> {
        if bytes.is_empty() {
            return Ok(());
        }
        if bytes.len() > MAX_INPUT_CHUNK {
            return Err(SshShellError::InputTooLarge);
        }
        self.try_send(Command::Input(bytes.to_vec()))
    }

    pub fn resize(&self, size: TerminalSize) -> Result<(), SshShellError> {
        self.try_send(Command::Resize(size.validate()?))
    }

    fn try_send(&self, command: Command) -> Result<(), SshShellError> {
        self.commands
            .try_send(command)
            .map_err(|error| match error {
                TrySendError::Full(_) => SshShellError::CommandQueueFull,
                TrySendError::Disconnected(_) => SshShellError::InputClosed,
            })
    }

    pub fn events(&self) -> &Receiver<SshShellEvent> {
        &self.events
    }

    /// Request a graceful close and wait for the worker to release its SSH channel.
    pub fn close(mut self) -> Result<(), SshShellError> {
        self.shutdown.store(true, Ordering::Release);
        self.join_worker()
    }

    fn join_worker(&mut self) -> Result<(), SshShellError> {
        match self.worker.take() {
            Some(worker) => worker.join().map_err(|_| SshShellError::WorkerPanicked),
            None => Ok(()),
        }
    }
}

impl Drop for SshShellHandle {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        // The worker uses non-blocking channel I/O and therefore observes shutdown.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn send_lifecycle_event(
    events: &SyncSender<SshShellEvent>,
    mut event: SshShellEvent,
    shutdown: &AtomicBool,
) {
    loop {
        match events.try_send(event) {
            Ok(()) | Err(TrySendError::Disconnected(_)) => return,
            Err(TrySendError::Full(returned)) => {
                if shutdown.load(Ordering::Acquire) {
                    return;
                }
                event = returned;
                thread::sleep(Duration::from_millis(8));
            }
        }
    }
}

fn run_shell(
    connection: AuthenticatedSshSession,
    size: TerminalSize,
    commands: Receiver<Command>,
    events: SyncSender<SshShellEvent>,
    shutdown: Arc<AtomicBool>,
) {
    #[cfg(any(target_os = "linux", windows))]
    if let Some(session) = connection.gssapi() {
        run_gssapi_shell(session, size, commands, events, shutdown);
        return;
    }

    let Some(session) = connection.session() else {
        send_lifecycle_event(
            &events,
            SshShellEvent::Failed(SshShellError::Transport),
            &shutdown,
        );
        return;
    };
    let mut channel = match session.channel_session() {
        Ok(channel) => channel,
        Err(_) => {
            send_lifecycle_event(
                &events,
                SshShellEvent::Failed(SshShellError::Transport),
                &shutdown,
            );
            return;
        }
    };
    if channel
        .request_pty(
            "xterm-256color",
            None,
            Some((size.columns, size.rows, 0, 0)),
        )
        .is_err()
    {
        send_lifecycle_event(
            &events,
            SshShellEvent::Failed(SshShellError::PtyRequest),
            &shutdown,
        );
        return;
    }
    if channel.shell().is_err() {
        send_lifecycle_event(
            &events,
            SshShellEvent::Failed(SshShellError::ShellStart),
            &shutdown,
        );
        return;
    }

    // Non-blocking mode lets the worker poll input/resize/close commands without
    // tying cancellation latency to a remote terminal read.
    session.set_blocking(false);
    send_lifecycle_event(&events, SshShellEvent::Started, &shutdown);
    let mut read_buffer = [0_u8; READ_BUFFER_SIZE];
    let mut pending_input = Vec::<u8>::new();
    let mut pending_resize = None;
    let mut closing = false;
    let mut output_truncated = false;

    while !closing && !shutdown.load(Ordering::Acquire) {
        loop {
            match commands.try_recv() {
                Ok(Command::Input(bytes)) => pending_input.extend_from_slice(&bytes),
                Ok(Command::Resize(next_size)) => pending_resize = Some(next_size),
                Err(TryRecvError::Disconnected) => {
                    closing = true;
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        if closing || shutdown.load(Ordering::Acquire) {
            break;
        }

        if let Some(next_size) = pending_resize {
            match channel.request_pty_size(next_size.columns, next_size.rows, None, None) {
                Ok(()) => pending_resize = None,
                Err(error) => {
                    if std::io::Error::from(error).kind() != ErrorKind::WouldBlock {
                        send_lifecycle_event(
                            &events,
                            SshShellEvent::Failed(SshShellError::Transport),
                            &shutdown,
                        );
                        closing = true;
                    }
                }
            }
        }

        if !pending_input.is_empty() {
            match channel.write(&pending_input) {
                Ok(0) => {}
                Ok(written) => {
                    pending_input.drain(..written);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(_) => {
                    send_lifecycle_event(
                        &events,
                        SshShellEvent::Failed(SshShellError::Transport),
                        &shutdown,
                    );
                    closing = true;
                    continue;
                }
            }
        }

        match channel.read(&mut read_buffer) {
            Ok(0) => {
                if channel.eof() {
                    break;
                }
            }
            Ok(read) => {
                let can_forward_output = if output_truncated {
                    match events.try_send(SshShellEvent::OutputTruncated) {
                        Ok(()) => {
                            output_truncated = false;
                            true
                        }
                        Err(TrySendError::Full(_)) => false,
                        Err(TrySendError::Disconnected(_)) => {
                            closing = true;
                            false
                        }
                    }
                } else {
                    true
                };
                if can_forward_output {
                    match events.try_send(SshShellEvent::Output(read_buffer[..read].to_vec())) {
                        Ok(()) => {}
                        Err(TrySendError::Full(_)) => output_truncated = true,
                        Err(TrySendError::Disconnected(_)) => closing = true,
                    }
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(_) => {
                send_lifecycle_event(
                    &events,
                    SshShellEvent::Failed(SshShellError::Transport),
                    &shutdown,
                );
                closing = true;
            }
        }

        if !closing {
            thread::sleep(Duration::from_millis(8));
        }
    }

    // Use a short bounded blocking window for graceful channel shutdown.
    session.set_blocking(true);
    session.set_timeout(1_000);
    let _ = channel.send_eof();
    let _ = channel.close();
    let status = channel.exit_status().ok();
    send_lifecycle_event(&events, SshShellEvent::Exited { status }, &shutdown);
}

#[cfg(any(target_os = "linux", windows))]
fn run_gssapi_shell(
    session: &crate::ssh_gssapi::GssapiSession,
    size: TerminalSize,
    commands: Receiver<Command>,
    events: SyncSender<SshShellEvent>,
    shutdown: Arc<AtomicBool>,
) {
    use crate::ssh_gssapi::channel_request_succeeded;
    use russh::ChannelMsg;
    use tokio::time::timeout;

    let duration = session.io_timeout;
    let result = session.runtime.block_on(async {
        let mut channel = timeout(duration, session.handle.channel_open_session())
            .await
            .map_err(|_| SshShellError::ChannelOpen)?
            .map_err(|_| SshShellError::ChannelOpen)?;
        timeout(
            duration,
            channel.request_pty(true, "xterm-256color", size.columns, size.rows, 0, 0, &[]),
        )
        .await
        .map_err(|_| SshShellError::PtyRequest)?
        .map_err(|_| SshShellError::PtyRequest)?;
        if !channel_request_succeeded(&mut channel, duration).await {
            return Err(SshShellError::PtyRequest);
        }
        timeout(duration, channel.request_shell(true))
            .await
            .map_err(|_| SshShellError::ShellStart)?
            .map_err(|_| SshShellError::ShellStart)?;
        if !channel_request_succeeded(&mut channel, duration).await {
            return Err(SshShellError::ShellStart);
        }
        send_lifecycle_event(&events, SshShellEvent::Started, &shutdown);

        let mut status = None;
        let mut truncated = false;
        while !shutdown.load(Ordering::Acquire) {
            // Process one queued command before polling output so input flooding
            // cannot starve remote output or grow an unbounded pending buffer.
            let command_result = match commands.try_recv() {
                Ok(Command::Input(bytes)) => timeout(duration, channel.data_bytes(bytes))
                    .await
                    .map_err(|_| SshShellError::Transport)?
                    .map_err(|_| SshShellError::Transport),
                Ok(Command::Resize(size)) => timeout(
                    duration,
                    channel.window_change(size.columns, size.rows, 0, 0),
                )
                .await
                .map_err(|_| SshShellError::Transport)?
                .map_err(|_| SshShellError::Transport),
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => Ok(()),
            };
            command_result?;
            match timeout(Duration::from_millis(8), channel.wait()).await {
                Ok(Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. })) => {
                    if truncated {
                        match events.try_send(SshShellEvent::OutputTruncated) {
                            Ok(()) => truncated = false,
                            Err(TrySendError::Full(_)) => continue,
                            Err(TrySendError::Disconnected(_)) => break,
                        }
                    }
                    match events.try_send(SshShellEvent::Output(data.to_vec())) {
                        Ok(()) => {}
                        Err(TrySendError::Full(_)) => truncated = true,
                        Err(TrySendError::Disconnected(_)) => break,
                    }
                }
                Ok(Some(ChannelMsg::ExitStatus { exit_status })) => {
                    status = i32::try_from(exit_status).ok();
                }
                Ok(Some(ChannelMsg::Close)) | Ok(None) => break,
                _ => {}
            }
        }
        let _ = timeout(Duration::from_secs(1), channel.eof()).await;
        let _ = timeout(Duration::from_secs(1), channel.close()).await;
        Ok(status)
    });
    match result {
        Ok(status) => send_lifecycle_event(&events, SshShellEvent::Exited { status }, &shutdown),
        Err(error) => send_lifecycle_event(&events, SshShellEvent::Failed(error), &shutdown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_output_queue_is_bounded_and_reports_truncation() {
        let (events, receiver) = mpsc::sync_channel(1);
        events.try_send(SshShellEvent::Output(vec![1])).unwrap();
        assert!(matches!(
            events.try_send(SshShellEvent::Output(vec![2])),
            Err(TrySendError::Full(_))
        ));
        assert!(matches!(
            events.try_send(SshShellEvent::OutputTruncated),
            Err(TrySendError::Full(_))
        ));
        assert_eq!(receiver.try_recv().unwrap(), SshShellEvent::Output(vec![1]));
        events.try_send(SshShellEvent::OutputTruncated).unwrap();
        assert_eq!(receiver.try_recv().unwrap(), SshShellEvent::OutputTruncated);
    }

    #[test]
    fn shutdown_does_not_wait_for_a_full_event_queue() {
        let (events, _receiver) = mpsc::sync_channel(1);
        events.try_send(SshShellEvent::Started).unwrap();
        let shutdown = AtomicBool::new(true);
        send_lifecycle_event(&events, SshShellEvent::Exited { status: None }, &shutdown);
    }

    #[test]
    fn terminal_dimensions_must_be_nonzero_and_bounded() {
        assert!(TerminalSize {
            columns: 80,
            rows: 24
        }
        .validate()
        .is_ok());
        assert_eq!(
            TerminalSize {
                columns: 0,
                rows: 24
            }
            .validate(),
            Err(SshShellError::InvalidTerminalSize)
        );
        assert_eq!(
            TerminalSize {
                columns: 80,
                rows: 70_000
            }
            .validate(),
            Err(SshShellError::InvalidTerminalSize)
        );
    }
}
