//! Ratatui adapter for the core-owned SFTP runtime.
use std::{
    fs, io,
    path::PathBuf,
    time::Duration,
};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use eiksy_core::{
    runtime_host::{RuntimeHostError, RuntimeSessionHost},
    runtime_sftp::RuntimeSftpEvent,
    sftp::SftpDirectoryEntry,
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
    Terminal,
};

const MAX_UPLOAD_BYTES: u64 = 16 * 1024 * 1024;

/// View-local state retained while an SFTP session is detached.
#[derive(Clone, Debug)]
pub struct SftpBrowserState {
    current_path: String,
    selected: usize,
}

impl Default for SftpBrowserState {
    fn default() -> Self {
        Self {
            current_path: "/".to_owned(),
            selected: 0,
        }
    }
}

/// Result of leaving the attached SFTP browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SftpBrowserExit {
    Detached,
    SwitchRequested,
}

enum InputMode {
    Download,
    Upload,
}

/// Attach a local browser to a core-owned SFTP worker. Leaving this view only
/// detaches it; the remote SFTP session remains alive for later reattachment.
pub fn run(
    host: &mut RuntimeSessionHost,
    session_id: &str,
    state: &mut SftpBrowserState,
) -> io::Result<SftpBrowserExit> {
    host.attach_sftp(session_id).map_err(map_host_error)?;
    let result = run_attached(host, session_id, state);
    match result {
        Ok(exit) => {
            host.detach_sftp(session_id).map_err(map_host_error)?;
            Ok(exit)
        }
        Err(error) => {
            let _ = host.detach_sftp(session_id);
            Err(error)
        }
    }
}

fn run_attached(
    host: &mut RuntimeSessionHost,
    session_id: &str,
    state: &mut SftpBrowserState,
) -> io::Result<SftpBrowserExit> {
    let _session = super::TerminalSession::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut current_path = state.current_path.clone();
    let mut entries: Vec<SftpDirectoryEntry> = Vec::new();
    let mut selected = state.selected;
    let mut status = "Loading remote directory…".to_owned();
    let mut input_mode: Option<InputMode> = None;
    let mut input = String::new();
    let mut pending_download: Option<PathBuf> = None;

    host.sftp_list_directory(session_id, current_path.clone())
        .map_err(map_host_error)?;

    loop {
        loop {
            match host
                .sftp_try_recv_event(session_id)
                .map_err(map_host_error)?
            {
                Some(RuntimeSftpEvent::Directory {
                    path,
                    entries: found,
                }) => {
                    current_path = path;
                    entries = found;
                    sort_entries(&mut entries);
                    selected = selected.min(entries.len().saturating_sub(1));
                    status = format!("{} item(s)", entries.len());
                }
                Some(RuntimeSftpEvent::Downloaded { remote, bytes }) => {
                    status = format!(
                        "Received {} bytes from {remote}; saving locally…",
                        bytes.len()
                    );
                    if let Some(local) = pending_download.take() {
                        if local.exists() {
                            status =
                                "Local destination already exists; download discarded".to_owned();
                        } else {
                            match fs::write(&local, bytes) {
                                Ok(()) => status = format!("Downloaded to {}", local.display()),
                                Err(error) => {
                                    status =
                                        format!("Download received but local write failed: {error}")
                                }
                            }
                        }
                    } else {
                        status = format!(
                            "Downloaded {} bytes from {remote}, but no local destination was recorded",
                            bytes.len()
                        );
                    }
                }
                Some(RuntimeSftpEvent::Uploaded { remote }) => {
                    status = format!("Uploaded {remote}");
                    host.sftp_list_directory(session_id, current_path.clone())
                        .map_err(map_host_error)?;
                }
                Some(RuntimeSftpEvent::Failed { operation, message }) => {
                    if operation == "download" || operation == "response queue" {
                        pending_download = None;
                    }
                    status = format!("{operation} failed: {message}");
                }
                None => break,
            }
        }

        let mut list_state = ListState::default();
        if !entries.is_empty() {
            list_state.select(Some(selected.min(entries.len() - 1)));
        }
        terminal.draw(|frame| {
            let areas = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(3), Constraint::Length(3), Constraint::Length(3)])
                .split(frame.area());
            let items: Vec<ListItem> = entries
                .iter()
                .map(|entry| {
                    let kind = if entry.is_directory { "[DIR] " } else { "[FILE]" };
                    let size = entry.size.map(|size| format!("  {size} B")).unwrap_or_default();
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
            frame.render_stateful_widget(list, areas[0], &mut list_state);
            let help = if input_mode.is_some() {
                Paragraph::new(format!("Path: {input}  · Enter confirm · Esc cancel"))
            } else {
                Paragraph::new(
                    "↑/↓ select · Enter open · Backspace parent · d download · u upload · r refresh · Ctrl+Shift+S switch · q detach",
                )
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
        if pending_download.is_some() {
            if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
                status = "Wait for the active download to finish before detaching".to_owned();
            }
            continue;
        }

        if matches!(key.code, KeyCode::Char('s' | 'S'))
            && key
                .modifiers
                .contains(KeyModifiers::CONTROL | KeyModifiers::SHIFT)
        {
            state.current_path = current_path.clone();
            state.selected = selected;
            return Ok(SftpBrowserExit::SwitchRequested);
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
                            let Some(entry) = entries.get(selected) else {
                                continue;
                            };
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
                            pending_download = Some(local);
                            if let Err(error) = host.sftp_download(session_id, remote.clone()) {
                                pending_download = None;
                                status = error.to_string();
                            } else {
                                status = format!("Downloading {remote}…");
                            }
                        }
                        InputMode::Upload => {
                            let local = PathBuf::from(value);
                            let Some(name) = local.file_name().and_then(|name| name.to_str())
                            else {
                                status = "Local path must include a valid file name".to_owned();
                                continue;
                            };
                            let metadata = match fs::metadata(&local) {
                                Ok(metadata) if metadata.is_file() => metadata,
                                _ => {
                                    status = "Local file does not exist".to_owned();
                                    continue;
                                }
                            };
                            if metadata.len() > MAX_UPLOAD_BYTES {
                                status = "Local file exceeds the 16 MiB transfer limit".to_owned();
                                continue;
                            }
                            let bytes = match fs::read(&local) {
                                Ok(bytes) => bytes,
                                Err(error) => {
                                    status = format!("Could not read local file: {error}");
                                    continue;
                                }
                            };
                            let remote = join_remote(&current_path, name);
                            match host.sftp_upload(session_id, remote.clone(), bytes) {
                                Ok(()) => status = format!("Uploading {remote}…"),
                                Err(error) => status = error.to_string(),
                            }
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
            KeyCode::Char('q') | KeyCode::Esc if pending_download.is_none() => {
                break;
            }
            KeyCode::Char('q') | KeyCode::Esc => {
                status = "Wait for the active download to finish before detaching".to_owned();
            }
            KeyCode::Up => selected = selected.saturating_sub(1),
            KeyCode::Down if !entries.is_empty() => {
                selected = (selected + 1).min(entries.len() - 1)
            }
            KeyCode::Enter => {
                if let Some(entry) = entries.get(selected) {
                    if entry.is_directory {
                        let path = join_remote(&current_path, &entry.name);
                        host.sftp_list_directory(session_id, path)
                            .map_err(map_host_error)?;
                        status = "Loading directory…".to_owned();
                    }
                }
            }
            KeyCode::Backspace => {
                let parent = remote_parent(&current_path);
                if parent != current_path {
                    host.sftp_list_directory(session_id, parent)
                        .map_err(map_host_error)?;
                    status = "Loading parent directory…".to_owned();
                }
            }
            KeyCode::Char('r') => {
                host.sftp_list_directory(session_id, current_path.clone())
                    .map_err(map_host_error)?;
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
    state.current_path = current_path;
    state.selected = selected;
    Ok(SftpBrowserExit::Detached)
}

fn sort_entries(entries: &mut [SftpDirectoryEntry]) {
    entries.sort_by(|left, right| {
        right
            .is_directory
            .cmp(&left.is_directory)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
}

fn map_host_error(error: RuntimeHostError) -> io::Error {
    io::Error::other(format!("SFTP runtime host: {error}"))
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
    use std::path::Path;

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
