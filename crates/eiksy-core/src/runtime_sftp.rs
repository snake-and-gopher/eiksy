//! Core-owned bounded SFTP worker runtime.
use crate::sftp::{SftpClient, SftpDirectoryEntry};
use crate::ssh_transport::AuthenticatedSshSession;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
        Arc,
    },
    thread::{self, JoinHandle},
};

const COMMAND_CAPACITY: usize = 4;
const EVENT_CAPACITY: usize = 4;
const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSftpError {
    Unavailable,
    QueueFull,
    FileTooLarge,
    WorkerStopped,
}
impl std::fmt::Display for RuntimeSftpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable => f.write_str("SFTP subsystem is unavailable"),
            Self::QueueFull => f.write_str("SFTP request queue is full"),
            Self::FileTooLarge => f.write_str("file exceeds the 16 MiB transfer limit"),
            Self::WorkerStopped => f.write_str("SFTP worker has stopped"),
        }
    }
}
impl std::error::Error for RuntimeSftpError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeSftpEvent {
    Directory {
        path: String,
        entries: Vec<SftpDirectoryEntry>,
    },
    Downloaded {
        remote: String,
        bytes: Vec<u8>,
    },
    Uploaded {
        remote: String,
    },
    Failed {
        operation: &'static str,
        message: String,
    },
}
type FileTask = Box<dyn FnOnce(&SftpClient) + Send>;
enum Command {
    Task(FileTask),
    List(String),
    Download(String),
    Upload { remote: String, bytes: Vec<u8> },
}

/// Owns one SFTP worker. Request and response queues are bounded.
pub struct RuntimeSftpWorker {
    commands: Option<SyncSender<Command>>,
    events: Receiver<RuntimeSftpEvent>,
    worker: Option<JoinHandle<()>>,
    response_overflowed: Arc<AtomicBool>,
}

impl RuntimeSftpWorker {
    pub fn start(connection: AuthenticatedSshSession) -> Result<Self, RuntimeSftpError> {
        let (command_tx, command_rx) = mpsc::sync_channel(COMMAND_CAPACITY);
        let (event_tx, event_rx) = mpsc::sync_channel(EVENT_CAPACITY);
        let response_overflowed = Arc::new(AtomicBool::new(false));
        let worker_overflowed = Arc::clone(&response_overflowed);
        let worker = thread::Builder::new()
            .name("eiksy-core-sftp".to_owned())
            .spawn(move || {
                let client = match SftpClient::open(&connection) {
                    Ok(client) => client,
                    Err(_) => {
                        let _ = event_tx.try_send(RuntimeSftpEvent::Failed {
                            operation: "initialize",
                            message: RuntimeSftpError::Unavailable.to_string(),
                        });
                        return;
                    }
                };
                while let Ok(command) = command_rx.recv() {
                    let event = match command {
                        Command::Task(task) => {
                            task(&client);
                            continue;
                        }
                        Command::List(path) => match client.list_directory_entries(&path) {
                            Ok(entries) => RuntimeSftpEvent::Directory { path, entries },
                            Err(error) => RuntimeSftpEvent::Failed {
                                operation: "list",
                                message: error.to_string(),
                            },
                        },
                        Command::Download(remote) => match client.read_file(&remote) {
                            Ok(bytes) => RuntimeSftpEvent::Downloaded { remote, bytes },
                            Err(error) => RuntimeSftpEvent::Failed {
                                operation: "download",
                                message: error.to_string(),
                            },
                        },
                        Command::Upload { remote, bytes } => {
                            match client.save_checked(&remote, &bytes, None) {
                                Ok(()) => RuntimeSftpEvent::Uploaded { remote },
                                Err(error) => RuntimeSftpEvent::Failed {
                                    operation: "upload",
                                    message: error.to_string(),
                                },
                            }
                        }
                    };
                    // Never block a worker because its view is detached or slow.
                    if event_tx.try_send(event).is_err() {
                        worker_overflowed.store(true, Ordering::Release);
                    }
                }
            })
            .map_err(|_| RuntimeSftpError::WorkerStopped)?;
        Ok(Self {
            commands: Some(command_tx),
            events: event_rx,
            worker: Some(worker),
            response_overflowed,
        })
    }

    pub fn edit(
        &self,
        path: String,
        content: Option<String>,
        original: Option<String>,
    ) -> Result<mpsc::Receiver<Result<String, String>>, RuntimeSftpError> {
        let (tx, rx) = mpsc::channel();
        self.send(Command::Task(Box::new(move |client| {
            let result = match content {
                None => client.editor_text(&path),
                Some(text) => client
                    .save_checked(&path, text.as_bytes(), original.as_deref())
                    .map(|_| String::new()),
            };
            let _ = tx.send(result);
        })))?;
        Ok(rx)
    }
    pub fn list_directory(&self, path: impl Into<String>) -> Result<(), RuntimeSftpError> {
        self.send(Command::List(path.into()))
    }
    pub fn download(&self, remote: impl Into<String>) -> Result<(), RuntimeSftpError> {
        self.send(Command::Download(remote.into()))
    }
    pub fn upload(
        &self,
        remote: impl Into<String>,
        bytes: Vec<u8>,
    ) -> Result<(), RuntimeSftpError> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(RuntimeSftpError::FileTooLarge);
        }
        self.send(Command::Upload {
            remote: remote.into(),
            bytes,
        })
    }
    pub fn try_recv_event(&self) -> Result<Option<RuntimeSftpEvent>, RuntimeSftpError> {
        if self.response_overflowed.swap(false, Ordering::AcqRel) {
            return Ok(Some(RuntimeSftpEvent::Failed {
                operation: "response queue",
                message: "SFTP responses were dropped because the view was too slow; refresh the directory"
                    .to_owned(),
            }));
        }
        match self.events.try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(RuntimeSftpError::WorkerStopped),
        }
    }
    fn send(&self, command: Command) -> Result<(), RuntimeSftpError> {
        match self
            .commands
            .as_ref()
            .ok_or(RuntimeSftpError::WorkerStopped)?
            .try_send(command)
        {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(RuntimeSftpError::QueueFull),
            Err(TrySendError::Disconnected(_)) => Err(RuntimeSftpError::WorkerStopped),
        }
    }
    pub fn close(mut self) {
        self.stop();
    }
    fn stop(&mut self) {
        self.commands.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Drop for RuntimeSftpWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_limit_is_sixteen_mib() {
        assert_eq!(MAX_FILE_BYTES, 16 * 1024 * 1024);
        assert_eq!(
            RuntimeSftpError::FileTooLarge.to_string(),
            "file exceeds the 16 MiB transfer limit"
        );
    }

    #[test]
    fn queue_and_worker_errors_have_stable_messages() {
        assert_eq!(
            RuntimeSftpError::QueueFull.to_string(),
            "SFTP request queue is full"
        );
        assert_eq!(
            RuntimeSftpError::WorkerStopped.to_string(),
            "SFTP worker has stopped"
        );
    }
}
