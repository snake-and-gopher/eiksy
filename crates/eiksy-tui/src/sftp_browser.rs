//! Interactive SFTP browser. All network and local file I/O runs on a worker
//! thread; the Ratatui event loop remains responsive.
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use eiksy_core::{
    sftp::{SftpClient, SftpDirectoryEntry},
    ssh_transport::AuthenticatedSshSession,
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
    Terminal,
};

const MAX_UPLOAD_BYTES: u64 = 16 * 1024 * 1024;

enum WorkerCommand {
    List(String),
    Download { remote: String, local: PathBuf },
    Upload { local: PathBuf, remote: String },
}

enum WorkerEvent {
    Directory {
        path: String,
        entries: Vec<SftpDirectoryEntry>,
    },
    Finished(String),
    Failed(String),
}

#[derive(Clone, Copy)]
enum InputMode {
    Download,
    Upload,
}

/// Run the remote file browser on an authenticated SSH session.
pub fn run(connection: AuthenticatedSshSession) -> io::Result<()> {
    let (command_tx, command_rx) = mpsc::channel();
    let (event_tx, event_rx) = mpsc::channel();
    thread::Builder::new()
        .name("eiksy-sftp-worker".to_owned())
        .spawn(move || {
            let client = match SftpClient::open(&connection) {
                Ok(client) => client,
                Err(error) => {
                    let _ = event_tx.send(WorkerEvent::Failed(error.to_string()));
                    return;
                }
            };
            let mut current_path = "/".to_owned();
            send_directory(&client, &event_tx, &current_path);
            while let Ok(command) = command_rx.recv() {
                match command {
                    WorkerCommand::List(path) => {
                        current_path = path;
                        send_directory(&client, &event_tx, &current_path);
                    }
                    WorkerCommand::Download { remote, local } => {
                        let result = client
                            .read_file(&remote)
                            .map_err(|error| error.to_string())
                            .and_then(|bytes| {
                                if local.exists() {
                                    return Err("local destination already exists".to_owned());
                                }
                                fs::write(&local, bytes)
                                    .map_err(|_| "could not write local file".to_owned())
                            });
                        match result {
                            Ok(()) => {
                                let _ = event_tx
                                    .send(WorkerEvent::Finished(format!("Downloaded {}", remote)));
                            }
                            Err(error) => {
                                let _ = event_tx.send(WorkerEvent::Failed(error));
                            }
                        }
                    }
                    WorkerCommand::Upload { local, remote } => {
                        let result = fs::metadata(&local)
                            .map_err(|_| "could not read local file metadata".to_owned())
                            .and_then(|metadata| {
                                if metadata.len() > MAX_UPLOAD_BYTES {
                                    return Err(
                                        "local file exceeds the 16 MiB transfer limit".to_owned()
                                    );
                                }
                                fs::read(&local).map_err(|_| "could not read local file".to_owned())
                            })
                            .and_then(|bytes| {
                                client
                                    .write_file(&remote, &bytes)
                                    .map_err(|error| error.to_string())
                            });
                        match result {
                            Ok(()) => {
                                let _ = event_tx
                                    .send(WorkerEvent::Finished(format!("Uploaded {}", remote)));
                                send_directory(&client, &event_tx, &current_path);
                            }
                            Err(error) => {
                                let _ = event_tx.send(WorkerEvent::Failed(error));
                            }
                        }
                    }
                }
            }
        })?;

    let _session = super::TerminalSession::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    let mut current_path = "/".to_owned();
    let mut entries = Vec::new();
    let mut selected = 0usize;
    let mut status = "Loading remote directory…".to_owned();
    let mut input_mode: Option<InputMode> = None;
    let mut input = String::new();

    loop {
        while let Ok(message) = event_rx.try_recv() {
            match message {
                WorkerEvent::Directory {
                    path,
                    entries: found,
                } => {
                    current_path = path;
                    entries = found;
                    entries.sort_by(|left, right| {
                        right
                            .is_directory
                            .cmp(&left.is_directory)
                            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                    });
                    selected = selected.min(entries.len().saturating_sub(1));
                    status = format!("{} item(s)", entries.len());
                }
                WorkerEvent::Finished(message) => status = message,
                WorkerEvent::Failed(message) => status = format!("Error: {message}"),
            }
        }

        let mut state = ListState::default();
        if !entries.is_empty() {
            state.select(Some(selected.min(entries.len() - 1)));
        }
        terminal.draw(|frame| {
            let areas = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Min(3),
                    Constraint::Length(3),
                    Constraint::Length(3),
                ])
                .split(frame.area());
            let items: Vec<ListItem> = entries
                .iter()
                .map(|entry| {
                    let kind = if entry.is_directory { "[DIR] " } else { "[FILE]" };
                    let size = entry
                        .size
                        .map(|size| format!("  {size} B"))
                        .unwrap_or_default();
                    ListItem::new(format!("{kind} {}{size}", entry.name))
                })
                .collect();
            let list = List::new(items)
                .block(
                    Block::default()
                        .title(format!(" SFTP · {} ", current_path))
                        .borders(Borders::ALL),
                )
                .highlight_symbol("▶ ");
            frame.render_stateful_widget(list, areas[0], &mut state);
            let help = if input_mode.is_some() {
                Paragraph::new(format!("Path: {input}  · Enter confirm · Esc cancel"))
            } else {
                Paragraph::new("↑/↓ select · Enter open · Backspace parent · d download · u upload (may replace remote file) · r refresh · q back")
            }
            .block(Block::default().borders(Borders::ALL));
            frame.render_widget(help, areas[1]);
            frame.render_widget(
                Paragraph::new(status.as_str()).block(Block::default().borders(Borders::ALL)),
                areas[2],
            );
        })?;

        if !event::poll(Duration::from_millis(60))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        if let Some(mode) = input_mode {
            match key.code {
                KeyCode::Esc => {
                    input_mode = None;
                    input.clear();
                    status = "Operation cancelled".to_owned();
                }
                KeyCode::Enter => {
                    let value = input.trim().to_owned();
                    input.clear();
                    input_mode = None;
                    if value.is_empty() {
                        status = "A local path is required".to_owned();
                        continue;
                    }
                    match mode {
                        InputMode::Download => {
                            if let Some(entry) = entries.get(selected) {
                                if entry.is_directory {
                                    status = "Select a file to download".to_owned();
                                    continue;
                                }
                                let local = PathBuf::from(value);
                                if local.exists() {
                                    status = "Local destination already exists".to_owned();
                                    continue;
                                }
                                let remote = join_remote(&current_path, &entry.name);
                                let _ = command_tx.send(WorkerCommand::Download { remote, local });
                                status = "Downloading…".to_owned();
                            }
                        }
                        InputMode::Upload => {
                            let local = PathBuf::from(value);
                            let Some(name) = local.file_name().and_then(|name| name.to_str())
                            else {
                                status = "Local path must include a valid file name".to_owned();
                                continue;
                            };
                            if !local.is_file() {
                                status = "Local file does not exist".to_owned();
                                continue;
                            }
                            let remote = join_remote(&current_path, name);
                            let _ = command_tx.send(WorkerCommand::Upload { local, remote });
                            status = "Uploading…".to_owned();
                        }
                    }
                }
                KeyCode::Backspace => {
                    input.pop();
                }
                KeyCode::Char(character) => input.push(character),
                _ => {}
            }
            continue;
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => break,
            KeyCode::Up => selected = selected.saturating_sub(1),
            KeyCode::Down if !entries.is_empty() => {
                selected = (selected + 1).min(entries.len() - 1);
            }
            KeyCode::Enter => {
                if let Some(entry) = entries.get(selected) {
                    if entry.is_directory {
                        let path = join_remote(&current_path, &entry.name);
                        let _ = command_tx.send(WorkerCommand::List(path));
                        status = "Loading directory…".to_owned();
                    }
                }
            }
            KeyCode::Backspace => {
                let parent = remote_parent(&current_path);
                if parent != current_path {
                    let _ = command_tx.send(WorkerCommand::List(parent));
                    status = "Loading parent directory…".to_owned();
                }
            }
            KeyCode::Char('r') => {
                let _ = command_tx.send(WorkerCommand::List(current_path.clone()));
                status = "Refreshing…".to_owned();
            }
            KeyCode::Char('d') => {
                if entries
                    .get(selected)
                    .is_some_and(|entry| !entry.is_directory)
                {
                    input_mode = Some(InputMode::Download);
                    input = format!("./{}", entries[selected].name);
                    status = "Choose a new local destination path".to_owned();
                } else {
                    status = "Select a file to download".to_owned();
                }
            }
            KeyCode::Char('u') => {
                input_mode = Some(InputMode::Upload);
                input.clear();
                status = "Enter the local file path to upload".to_owned();
            }
            _ => {}
        }
    }
    drop(command_tx);
    Ok(())
}

fn send_directory(client: &SftpClient, sender: &mpsc::Sender<WorkerEvent>, path: &str) {
    match client.list_directory_entries(path) {
        Ok(entries) => {
            let _ = sender.send(WorkerEvent::Directory {
                path: path.to_owned(),
                entries,
            });
        }
        Err(error) => {
            let _ = sender.send(WorkerEvent::Failed(error.to_string()));
        }
    }
}

fn join_remote(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", parent.trim_end_matches('/'), name)
    }
}

fn remote_parent(path: &str) -> String {
    if path == "/" {
        return "/".to_owned();
    }
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(index) => trimmed[..index].to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_paths_join_and_navigate_without_duplicate_slashes() {
        assert_eq!(join_remote("/", "etc"), "/etc");
        assert_eq!(join_remote("/var/log", "app.log"), "/var/log/app.log");
        assert_eq!(remote_parent("/var/log/app"), "/var/log");
        assert_eq!(remote_parent("/var"), "/");
        assert_eq!(remote_parent("/"), "/");
    }

    #[test]
    fn upload_uses_only_the_local_file_name_for_remote_destination() {
        let name = Path::new("/tmp/report.txt")
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap();
        assert_eq!(join_remote("/home/user", name), "/home/user/report.txt");
    }
}
