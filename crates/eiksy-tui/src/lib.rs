//! Terminal-first application adapter. Business rules and security decisions
//! stay in the shared core; this module only coordinates user interaction.
pub mod ssh_terminal;

use std::{
    env,
    error::Error,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use eiksy_core::{
    persistence::WorkspaceStore,
    secure_storage::OsKeyring,
    sessions::SessionProfile,
    ssh_connection::{connect_ssh_profile, SshConnectionError},
    ssh_profiles::import_openssh_profiles,
    ssh_shell::{SshShellHandle, TerminalSize},
    ssh_transport::{AuthenticatedSshSession, KnownHostsStore, SshTransportError},
    vault::{SecureStorageManager, SecureStorageState},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
    Terminal,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const IO_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_HOST_KEY_APPROVALS: usize = 16;

struct TerminalSession;

impl TerminalSession {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        if let Err(error) = execute!(io::stdout(), EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(error);
        }
        Ok(Self)
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

enum MenuAction {
    Connect(usize),
    ImportSshConfig,
    Quit,
}

/// Start the console workflow. The workspace and secure store are Rust-native
/// and are never shared with the legacy Go/Wails application.
pub fn run() -> Result<(), Box<dyn Error>> {
    let paths = AppPaths::discover()?;
    fs::create_dir_all(&paths.data_dir)?;
    let mut workspace = WorkspaceStore::open(&paths.data_dir)?;
    workspace.save()?;
    let mut profiles = workspace.document().sessions.clone();
    let known_hosts = KnownHostsStore::new(paths.data_dir.join("known_hosts"));

    loop {
        match run_menu(&profiles)? {
            MenuAction::Quit => return Ok(()),
            MenuAction::ImportSshConfig => {
                match import_default_ssh_config(&mut profiles, &mut workspace, &paths.ssh_config) {
                    Ok(count) => println!("Imported or updated {count} SSH profile(s)."),
                    Err(error) => eprintln!("SSH config import: {error}"),
                }
                wait_for_enter()?;
            }
            MenuAction::Connect(index) => {
                let Some(profile) = profiles.get(index).cloned() else {
                    continue;
                };
                if let Err(error) = connect_and_open_shell(
                    &profile,
                    &profiles,
                    &paths.data_dir,
                    &known_hosts,
                ) {
                    eprintln!("\nConnection failed: {error}");
                    wait_for_enter()?;
                }
            }
        }
    }
}

struct AppPaths {
    data_dir: PathBuf,
    ssh_config: PathBuf,
}

impl AppPaths {
    fn discover() -> io::Result<Self> {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("USERPROFILE").map(PathBuf::from))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "home directory is unavailable")
            })?;

        #[cfg(target_os = "windows")]
        let data_dir = env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"))
            .join("Eiksy");
        #[cfg(target_os = "macos")]
        let data_dir = home
            .join("Library")
            .join("Application Support")
            .join("Eiksy");
        #[cfg(all(unix, not(target_os = "macos")))]
        let data_dir = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"))
            .join("eiksy");

        Ok(Self {
            data_dir,
            ssh_config: home.join(".ssh").join("config"),
        })
    }
}

fn run_menu(profiles: &[SessionProfile]) -> io::Result<MenuAction> {
    let _session = TerminalSession::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    let mut selected = 0usize;

    loop {
        let mut state = ListState::default();
        if !profiles.is_empty() {
            selected = selected.min(profiles.len() - 1);
            state.select(Some(selected));
        } else {
            state.select(None);
        }
        terminal.draw(|frame| {
            let areas = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(3), Constraint::Length(3)])
                .split(frame.area());
            let items: Vec<ListItem> = profiles
                .iter()
                .map(|profile| {
                    ListItem::new(format!(
                        "{}  {}@{}:{}{}",
                        profile.name,
                        profile.username,
                        profile.host,
                        profile.port,
                        if profile.options.contains_key("ssh.proxy_jump") {
                            "  [ProxyJump]"
                        } else {
                            ""
                        }
                    ))
                })
                .collect();
            let list = List::new(items)
                .block(
                Block::default()
                    .title(" SSH profiles ")
                    .borders(Borders::ALL),
            )
                .highlight_symbol("▶ ");
            frame.render_stateful_widget(list, areas[0], &mut state);
            let help = Paragraph::new(
                "↑/↓ select  Enter connect  i import ~/.ssh/config  q quit",
            )
            .block(Block::default().borders(Borders::ALL));
            frame.render_widget(help, areas[1]);
        })?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(MenuAction::Quit),
                KeyCode::Up if !profiles.is_empty() => {
                    selected = selected.saturating_sub(1);
                }
                KeyCode::Down if !profiles.is_empty() => {
                    selected = (selected + 1).min(profiles.len() - 1);
                }
                KeyCode::Enter if !profiles.is_empty() => {
                    return Ok(MenuAction::Connect(selected));
                }
                KeyCode::Char('i') | KeyCode::Char('I') => {
                    return Ok(MenuAction::ImportSshConfig);
                }
                _ => {}
            }
        }
    }
}

fn import_default_ssh_config(
    profiles: &mut Vec<SessionProfile>,
    workspace: &mut WorkspaceStore,
    config_path: &Path,
) -> Result<usize, Box<dyn Error>> {
    let input = fs::read_to_string(config_path)?;
    let imported = import_openssh_profiles(&input);
    if imported.is_empty() {
        return Ok(0);
    }

    let imported_count = imported.len();
    let merged = merge_imported_profiles(profiles, imported);
    let settings = workspace.document().settings.clone();
    workspace.replace(merged.clone(), settings)?;
    *profiles = merged;
    Ok(imported_count)
}

fn merge_imported_profiles(
    existing_profiles: &[SessionProfile],
    imported_profiles: Vec<SessionProfile>,
) -> Vec<SessionProfile> {
    let mut merged = existing_profiles.to_vec();
    for mut imported in imported_profiles {
        if let Some(existing) = merged.iter().find(|item| item.id == imported.id) {
            // Config refresh updates connection metadata but never silently
            // replaces a user's explicit authentication choice or secret refs.
            imported.authentication_method = existing.authentication_method;
            imported.secret_ref = existing.secret_ref.clone();
            imported.private_key_passphrase_ref = existing.private_key_passphrase_ref.clone();
            if let Some(target) = merged.iter_mut().find(|item| item.id == imported.id) {
                *target = imported;
            }
        } else {
            merged.push(imported);
        }
    }
    merged
}

fn connect_and_open_shell(
    profile: &SessionProfile,
    profiles: &[SessionProfile],
    data_dir: &Path,
    known_hosts: &KnownHostsStore,
) -> Result<(), Box<dyn Error>> {
    let mut storage = SecureStorageManager::new(data_dir, OsKeyring);
    match storage.state() {
        SecureStorageState::Uninitialized => storage.initialize()?,
        SecureStorageState::Locked => storage.unlock()?,
        SecureStorageState::Unlocked => {}
    }

    let connection = connect_with_host_key_approval(
        profile,
        profiles,
        &storage,
        known_hosts,
    )?;
    let (columns, rows) = crossterm::terminal::size()?;
    let shell = SshShellHandle::start(
        connection,
        TerminalSize {
            columns: u32::from(columns),
            rows: u32::from(rows),
        },
    )
    .map_err(|error| io::Error::other(format!("cannot start SSH shell: {error:?}")))?;
    println!(
        "Connected to {}. Press Ctrl+D to close the remote shell.",
        profile.name
    );
    ssh_terminal::run_ssh_terminal(shell)?;
    Ok(())
}

fn connect_with_host_key_approval(
    profile: &SessionProfile,
    profiles: &[SessionProfile],
    storage: &SecureStorageManager<OsKeyring>,
    known_hosts: &KnownHostsStore,
) -> Result<AuthenticatedSshSession, Box<dyn Error>> {
    for _ in 0..MAX_HOST_KEY_APPROVALS {
        match connect_ssh_profile(
            profile,
            profiles,
            storage,
            known_hosts,
            CONNECT_TIMEOUT,
            IO_TIMEOUT,
        ) {
            Ok(connection) => return Ok(connection),
            Err(SshConnectionError::Transport(
                SshTransportError::HostKeyTrustRequired(observation),
            )) => {
                println!(
                    "\nUnknown SSH host key\nHost: {}:{}\nFingerprint: {}",
                    observation.host(),
                    observation.port(),
                    observation.fingerprint()
                );
                print!("Trust this key and continue? [y/N] ");
                io::stdout().flush()?;
                let mut answer = String::new();
                io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "host key was not approved",
                    )
                    .into());
                }
                known_hosts.trust(observation)?;
            }
            Err(error) => return Err(io::Error::other(error.to_string()).into()),
        }
    }

    Err(io::Error::other("too many untrusted SSH hosts in one route").into())
}

fn wait_for_enter() -> io::Result<()> {
    print!("\nPress Enter to return to the profile list...");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_import_updates_existing_aliases_without_duplicates() {
        let mut profiles = vec![SessionProfile {
            id: "prod".into(),
            name: "Old name".into(),
            ..SessionProfile::default()
        }];
        let imported = import_openssh_profiles(
            "Host prod\n HostName prod.example.net\n User deploy\n\nHost staging\n HostName staging.example.net\n User deploy\n",
        );
        profiles[0].authentication_method = eiksy_core::sessions::SshAuthenticationMethod::Password;
        profiles[0].secret_ref = Some("ssh:prod:password".into());
        let profiles = merge_imported_profiles(&profiles, imported);
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].host, "prod.example.net");
        assert_eq!(
            profiles[0].authentication_method,
            eiksy_core::sessions::SshAuthenticationMethod::Password
        );
        assert_eq!(profiles[0].secret_ref.as_deref(), Some("ssh:prod:password"));
        assert_eq!(profiles[1].id, "staging");
    }
}
