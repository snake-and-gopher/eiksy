//! Terminal-first application adapter. Business rules and security decisions
//! stay in the shared core; this module only coordinates user interaction.
mod profile_auth_ui;
pub mod sftp_browser;
pub mod ssh_terminal;

use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fs,
    io::{self, Read, Write},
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
    runtime_host::RuntimeSessionHost,
    runtime_sessions::{RuntimeSessionManager, RuntimeSessionProtocol, RuntimeSessionState},
    secure_storage::OsKeyring,
    sessions::{HistoryEntry, SessionProfile},
    ssh_connection::{connect_ssh_profile, SshConnectionError},
    ssh_profiles::{
        import_openssh_profiles, merge_imported_profiles, resolve_ssh_route, CONFIG_MANAGED_OPTION,
        PROXY_JUMP_OPTION,
    },
    ssh_shell::TerminalSize,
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
    BrowseFiles(usize),
    AddProfile,
    EditProfile(usize),
    DeleteProfile(usize),
    ConfigureAuthentication(usize),
    ToggleSecureStorage,
    ShowHistory,
    ShowRuntimeSessions,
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
    let startup_notice =
        match import_default_ssh_config(&mut profiles, &mut workspace, &paths.ssh_config) {
            Ok(conflicts) if conflicts > 0 => format!(
                "SSH config: {conflicts} alias conflict(s) retained their saved endpoint."
            ),
            Ok(_) => String::new(),
            Err(error) => format!("SSH config was not refreshed: {error}"),
        };
    let mut storage = SecureStorageManager::new(&paths.data_dir, OsKeyring);
    let known_hosts = KnownHostsStore::new(paths.data_dir.join("known_hosts"));
    let mut runtime_sessions = RuntimeSessionManager::new();
    let mut runtime_host = RuntimeSessionHost::new();
    let mut sftp_view_states = BTreeMap::<String, sftp_browser::SftpBrowserState>::new();
    let mut open_runtime_sessions = false;

    loop {
        sftp_view_states.retain(|id, _| runtime_sessions.get(id).is_some());
        let action = if open_runtime_sessions {
            open_runtime_sessions = false;
            MenuAction::ShowRuntimeSessions
        } else {
            run_menu(
                &profiles,
                &workspace.document().history,
                runtime_sessions.len(),
                storage.state(),
                &startup_notice,
            )?
        };
        match action {
            MenuAction::Quit => return Ok(()),
            MenuAction::ShowHistory => run_history(&workspace.document().history)?,
            MenuAction::ShowRuntimeSessions => {
                if let Some((session_id, protocol)) =
                    run_runtime_sessions(&mut runtime_sessions, &mut runtime_host, &profiles)?
                {
                    let selected_state = runtime_sessions
                        .get(&session_id)
                        .map(|session| (session.profile_id.clone(), session.state));
                    if let Some((profile_id, state)) = selected_state {
                        let result = if protocol == RuntimeSessionProtocol::Sftp
                            && state == RuntimeSessionState::Connected
                        {
                            let view_state =
                                sftp_view_states.entry(session_id.clone()).or_default();
                            match sftp_browser::run(&mut runtime_host, &session_id, view_state) {
                                Ok(sftp_browser::SftpBrowserExit::Detached) => Ok(()),
                                Ok(sftp_browser::SftpBrowserExit::SwitchRequested) => {
                                    open_runtime_sessions = true;
                                    Ok(())
                                }
                                Err(error) => Err(Box::new(error) as Box<dyn Error>),
                            }
                        } else if protocol == RuntimeSessionProtocol::SshShell
                            && state == RuntimeSessionState::Connected
                        {
                            match ssh_terminal::run_ssh_terminal(&mut runtime_host, &session_id) {
                                Ok(ssh_terminal::SshTerminalExit::RemoteClosed) => {
                                    runtime_sessions.mark_disconnected(
                                        &session_id,
                                        current_unix_timestamp()?,
                                    )?;
                                    Ok(())
                                }
                                Ok(ssh_terminal::SshTerminalExit::LocalDisconnect) => Ok(()),
                                Ok(ssh_terminal::SshTerminalExit::SwitchRequested) => {
                                    open_runtime_sessions = true;
                                    Ok(())
                                }
                                Err(error) => {
                                    if !runtime_host.session_ids().contains(&session_id.as_str()) {
                                        runtime_sessions.mark_disconnected(
                                            &session_id,
                                            current_unix_timestamp()?,
                                        )?;
                                    }
                                    Err(Box::new(error) as Box<dyn Error>)
                                }
                            }
                        } else if let Some(profile) = profiles
                            .iter()
                            .find(|profile| profile.id == profile_id)
                            .cloned()
                        {
                            match protocol {
                                RuntimeSessionProtocol::SshShell => connect_and_open_shell(
                                    &profile,
                                    &mut profiles,
                                    &mut workspace,
                                    &storage,
                                    &known_hosts,
                                    &mut runtime_sessions,
                                    &mut runtime_host,
                                    &mut open_runtime_sessions,
                                    Some(session_id),
                                ),
                                RuntimeSessionProtocol::Sftp => connect_and_open_sftp(
                                    &profile,
                                    &mut profiles,
                                    &mut workspace,
                                    &storage,
                                    &known_hosts,
                                    &mut runtime_sessions,
                                    &mut runtime_host,
                                    &mut sftp_view_states,
                                    &mut open_runtime_sessions,
                                    Some(session_id),
                                ),
                            }
                        } else {
                            eprintln!("The profile for this runtime session no longer exists.");
                            runtime_sessions.close(&session_id)?;
                            wait_for_enter()?;
                            Ok(())
                        };
                        if let Err(error) = result {
                            eprintln!("\nReconnect failed: {error}");
                            wait_for_enter()?;
                        }
                    } else {
                        eprintln!("The profile for this runtime session no longer exists.");
                        runtime_sessions.close(&session_id)?;
                        wait_for_enter()?;
                    }
                }
            }
            MenuAction::AddProfile => {
                match create_profile_interactively(&profiles) {
                    Ok(profile) => {
                        profiles.push(profile);
                        persist_profiles(&profiles, &mut workspace)?;
                        println!("SSH profile created.");
                    }
                    Err(error) => eprintln!("Create profile: {error}"),
                }
                wait_for_enter()?;
            }
            MenuAction::EditProfile(index) => {
                if let Some(profile) = profiles.get(index).cloned() {
                    match edit_profile_interactively(&profile, &profiles) {
                        Ok(updated) => {
                            profiles[index] = updated;
                            persist_profiles(&profiles, &mut workspace)?;
                            println!("SSH profile updated.");
                        }
                        Err(error) => eprintln!("Edit profile: {error}"),
                    }
                }
                wait_for_enter()?;
            }
            MenuAction::DeleteProfile(index) => {
                if let Some(profile) = profiles.get(index) {
                    if confirm_delete(&profile.name)? {
                        profiles.remove(index);
                        persist_profiles(&profiles, &mut workspace)?;
                        println!("SSH profile deleted.");
                    }
                }
                wait_for_enter()?;
            }
            MenuAction::ConfigureAuthentication(index) => {
                if let Some(profile) = profiles.get(index) {
                    match profile_auth_ui::configure(profile, &mut workspace, &mut storage) {
                        Ok(true) => {
                            profiles = workspace.document().sessions.clone();
                            println!("SSH authentication updated.");
                        }
                        Ok(false) => {}
                        Err(error) => eprintln!("Authentication setup: {error}"),
                    }
                }
                wait_for_enter()?;
            }
            MenuAction::ToggleSecureStorage => {
                if let Err(error) = profile_auth_ui::toggle_storage(&mut storage) {
                    eprintln!("Secure storage: {error}");
                }
                wait_for_enter()?;
            }
            MenuAction::Connect(index) => {
                let Some(profile) = profiles.get(index).cloned() else {
                    continue;
                };
                if let Err(error) = connect_and_open_shell(
                    &profile,
                    &mut profiles,
                    &mut workspace,
                    &storage,
                    &known_hosts,
                    &mut runtime_sessions,
                    &mut runtime_host,
                    &mut open_runtime_sessions,
                    None,
                ) {
                    eprintln!("\nConnection failed: {error}");
                    wait_for_enter()?;
                }
            }
            MenuAction::BrowseFiles(index) => {
                let Some(profile) = profiles.get(index).cloned() else {
                    continue;
                };
                if let Err(error) = connect_and_open_sftp(
                    &profile,
                    &mut profiles,
                    &mut workspace,
                    &storage,
                    &known_hosts,
                    &mut runtime_sessions,
                    &mut runtime_host,
                    &mut sftp_view_states,
                    &mut open_runtime_sessions,
                    None,
                ) {
                    eprintln!("\nSFTP failed: {error}");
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

fn run_menu(
    profiles: &[SessionProfile],
    history: &[HistoryEntry],
    runtime_count: usize,
    storage_state: SecureStorageState,
    startup_notice: &str,
) -> io::Result<MenuAction> {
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
                .constraints([Constraint::Min(3), Constraint::Length(6)])
                .split(frame.area());
            let items: Vec<ListItem> = profiles
                .iter()
                .map(|profile| {
                    ListItem::new(format!(
                        "{}  [{}]  {}@{}:{}  ({}){}{}",
                        profile.name,
                        profile.id,
                        profile.username,
                        profile.host,
                        profile.port,
                        profile_auth_ui::authentication_label(profile.authentication_method),
                        if profile.options.contains_key(PROXY_JUMP_OPTION) {
                            "  [ProxyJump]"
                        } else {
                            ""
                        },
                        profile
                            .last_launched_at
                            .as_deref()
                            .and_then(|value| value.parse::<u64>().ok())
                            .map(|value| format!("  [last: {}]", format_utc_timestamp(value)))
                            .unwrap_or_default()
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
            let help = Paragraph::new(format!(
                "↑/↓ select  Enter shell  s SFTP  h history ({})  r sessions ({})\n a add  e edit  c authentication  d delete  u secure storage ({})  q quit\n{}",
                history.len(),
                runtime_count,
                profile_auth_ui::storage_label(storage_state),
                startup_notice
            ))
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
                KeyCode::Char('s') | KeyCode::Char('S') if !profiles.is_empty() => {
                    return Ok(MenuAction::BrowseFiles(selected));
                }
                KeyCode::Char('h') | KeyCode::Char('H') => {
                    return Ok(MenuAction::ShowHistory);
                }
                KeyCode::Char('r') | KeyCode::Char('R') => {
                    return Ok(MenuAction::ShowRuntimeSessions);
                }
                KeyCode::Char('a') | KeyCode::Char('A') => {
                    return Ok(MenuAction::AddProfile);
                }
                KeyCode::Char('e') | KeyCode::Char('E') if !profiles.is_empty() => {
                    return Ok(MenuAction::EditProfile(selected));
                }
                KeyCode::Char('d') | KeyCode::Char('D') if !profiles.is_empty() => {
                    return Ok(MenuAction::DeleteProfile(selected));
                }
                KeyCode::Char('c') | KeyCode::Char('C') if !profiles.is_empty() => {
                    return Ok(MenuAction::ConfigureAuthentication(selected));
                }
                KeyCode::Char('u') | KeyCode::Char('U') => {
                    return Ok(MenuAction::ToggleSecureStorage);
                }
                _ => {}
            }
        }
    }
}

fn run_history(history: &[HistoryEntry]) -> io::Result<()> {
    let _session = TerminalSession::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    let mut selected = 0usize;
    let entries: Vec<ListItem> = history
        .iter()
        .rev()
        .map(|entry| {
            let timestamp = entry
                .launched_at
                .parse::<u64>()
                .map(format_utc_timestamp)
                .unwrap_or_else(|_| "unknown time".to_owned());
            ListItem::new(format!("{}  ·  {}", timestamp, entry.profile_name))
        })
        .collect();

    loop {
        let mut state = ListState::default();
        if !entries.is_empty() {
            selected = selected.min(entries.len() - 1);
            state.select(Some(selected));
        }
        terminal.draw(|frame| {
            let areas = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(3), Constraint::Length(3)])
                .split(frame.area());
            let list = List::new(entries.clone())
                .block(
                    Block::default()
                        .title(format!(" Recent SSH sessions · {} ", entries.len()))
                        .borders(Borders::ALL),
                )
                .highlight_symbol("▶ ");
            frame.render_stateful_widget(list, areas[0], &mut state);
            frame.render_widget(
                Paragraph::new("↑/↓ select  Esc/q back")
                    .block(Block::default().borders(Borders::ALL)),
                areas[1],
            );
        })?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                KeyCode::Up => selected = selected.saturating_sub(1),
                KeyCode::Down if !entries.is_empty() => {
                    selected = (selected + 1).min(entries.len() - 1);
                }
                _ => {}
            }
        }
    }
}

fn run_runtime_sessions(
    manager: &mut RuntimeSessionManager,
    runtime_host: &mut RuntimeSessionHost,
    profiles: &[SessionProfile],
) -> io::Result<Option<(String, RuntimeSessionProtocol)>> {
    let _session = TerminalSession::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    let mut selected = 0usize;

    loop {
        let sessions: Vec<(String, String, RuntimeSessionProtocol, bool)> = manager
            .list()
            .into_iter()
            .map(|session| {
                let profile_exists = profiles
                    .iter()
                    .any(|profile| profile.id == session.profile_id);
                (
                    session.id.clone(),
                    format!(
                        "{}  ·  {}  ·  {:?} · {:?}{}",
                        session.profile_name,
                        session.profile_id,
                        session.protocol,
                        session.state,
                        if profile_exists {
                            ""
                        } else {
                            "  [profile missing]"
                        }
                    ),
                    session.protocol,
                    profile_exists
                        && (session.state == RuntimeSessionState::Disconnected
                            || session.protocol == RuntimeSessionProtocol::SshShell
                            || session.protocol == RuntimeSessionProtocol::Sftp),
                )
            })
            .collect();
        let items: Vec<ListItem> = sessions
            .iter()
            .map(|(_, label, _, _)| ListItem::new(label.clone()))
            .collect();
        let mut state = ListState::default();
        if !items.is_empty() {
            selected = selected.min(items.len() - 1);
            state.select(Some(selected));
        }

        terminal.draw(|frame| {
            let areas = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(3), Constraint::Length(3)])
                .split(frame.area());
            let list = List::new(items.clone())
                .block(
                    Block::default()
                        .title(format!(" Runtime sessions · {} ", items.len()))
                        .borders(Borders::ALL),
                )
                .highlight_symbol("▶ ");
            frame.render_stateful_widget(list, areas[0], &mut state);
            frame.render_widget(
                Paragraph::new(
                    "↑/↓ select  Enter reconnect (SSH/SFTP)  d close record  Esc/q back",
                )
                .block(Block::default().borders(Borders::ALL)),
                areas[1],
            );
        })?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => return Ok(None),
                KeyCode::Up => selected = selected.saturating_sub(1),
                KeyCode::Down if !items.is_empty() => {
                    selected = (selected + 1).min(items.len() - 1);
                }
                KeyCode::Enter if sessions.get(selected).is_some_and(|item| item.3) => {
                    return Ok(sessions.get(selected).map(|item| (item.0.clone(), item.2)));
                }
                KeyCode::Char('d') | KeyCode::Char('D') => {
                    if let Some((id, _, _, _)) = sessions.get(selected) {
                        if runtime_host.session_ids().contains(&id.as_str()) {
                            runtime_host.close_session(id).map_err(|error| {
                                io::Error::other(format!("cannot close SSH runtime: {error}"))
                            })?;
                        }
                        manager.close(id).map_err(|error| {
                            io::Error::other(format!("cannot close runtime session: {error}"))
                        })?;
                        selected = selected.saturating_sub(1);
                    }
                }
                _ => {}
            }
        }
    }
}

fn current_unix_timestamp() -> Result<u64, Box<dyn Error>> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs())
}

fn new_runtime_session_id(profile_id: &str) -> Result<String, Box<dyn Error>> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    Ok(format!("{profile_id}-{nonce:x}"))
}

fn persist_profiles(
    profiles: &[SessionProfile],
    workspace: &mut WorkspaceStore,
) -> Result<(), Box<dyn Error>> {
    let settings = workspace.document().settings.clone();
    workspace.replace(profiles.to_vec(), settings)?;
    Ok(())
}

fn create_profile_interactively(
    profiles: &[SessionProfile],
) -> Result<SessionProfile, Box<dyn Error>> {
    println!("\nCreate SSH profile (configure authentication using C afterwards).");
    let name = prompt_value("Name", "")?;
    let host = prompt_value("Host", "")?;
    let port = prompt_value("Port", "22")?;
    let username = prompt_value("Username", "")?;
    let id = unique_profile_id(&name, profiles)?;
    let mut profile = SessionProfile {
        id,
        name,
        protocol_id: "ssh".to_owned(),
        host,
        port: parse_port(&port)?,
        username,
        ..SessionProfile::default()
    };
    validate_profile_fields(&profile)?;
    prompt_proxy_jump(&mut profile, profiles)?;
    Ok(profile)
}

fn edit_profile_interactively(
    existing: &SessionProfile,
    profiles: &[SessionProfile],
) -> Result<SessionProfile, Box<dyn Error>> {
    println!("\nEdit SSH profile. Leave a value empty to keep it unchanged.");
    let mut updated = existing.clone();
    updated.name = prompt_value("Name", &existing.name)?;
    updated.host = prompt_value("Host", &existing.host)?;
    let port = prompt_value("Port", &existing.port.to_string())?;
    updated.port = parse_port(&port)?;
    updated.username = prompt_value("Username", &existing.username)?;
    validate_profile_fields(&updated)?;
    prompt_proxy_jump(&mut updated, profiles)?;
    if (updated.host != existing.host
        || updated.port != existing.port
        || updated.username != existing.username)
        && (existing.secret_ref.is_some() || existing.private_key_passphrase_ref.is_some())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "change authentication to Agent or Kerberos first, then edit the endpoint and configure new credentials",
        )
        .into());
    }
    // Editing connection metadata transfers ownership from ssh config to the user.
    updated.options.remove(CONFIG_MANAGED_OPTION);
    Ok(updated)
}

fn prompt_proxy_jump(
    profile: &mut SessionProfile,
    profiles: &[SessionProfile],
) -> Result<(), Box<dyn Error>> {
    let current = profile
        .options
        .get(PROXY_JUMP_OPTION)
        .map(String::as_str)
        .unwrap_or("none");
    let jump = prompt_value("ProxyJump profile ID (none for direct)", current)?;
    if jump.eq_ignore_ascii_case("none") {
        profile.options.remove(PROXY_JUMP_OPTION);
    } else {
        profile.options.insert(PROXY_JUMP_OPTION.to_owned(), jump);
    }
    resolve_ssh_route(profile, profiles)?;
    Ok(())
}

fn prompt_value(label: &str, current: &str) -> Result<String, Box<dyn Error>> {
    if current.is_empty() {
        print!("{label}: ");
    } else {
        print!("{label} [{current}]: ");
    }
    io::stdout().flush()?;
    let mut value = String::new();
    io::stdin().read_line(&mut value)?;
    let value = value.trim();
    Ok(if value.is_empty() {
        current.to_owned()
    } else {
        value.to_owned()
    })
}

fn parse_port(value: &str) -> Result<u16, Box<dyn Error>> {
    let port = value.parse::<u16>()?;
    if port == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "port must be between 1 and 65535",
        )
        .into());
    }
    Ok(port)
}

fn validate_profile_fields(profile: &SessionProfile) -> Result<(), Box<dyn Error>> {
    if profile.name.trim().is_empty() {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "profile name cannot be empty").into(),
        );
    }
    if profile.host.trim().is_empty()
        || profile.host.chars().any(char::is_whitespace)
        || profile.host.contains('/')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "host must be a hostname or IP address",
        )
        .into());
    }
    if profile.username.trim().is_empty() || profile.username.chars().any(char::is_whitespace) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "username cannot be empty or contain whitespace",
        )
        .into());
    }
    if profile.port == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "port must be between 1 and 65535",
        )
        .into());
    }
    Ok(())
}

fn unique_profile_id(name: &str, existing: &[SessionProfile]) -> Result<String, Box<dyn Error>> {
    let slug: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect();
    let base = slug.trim_matches('-');
    let base = if base.is_empty() {
        "ssh-profile".to_owned()
    } else {
        base.to_owned()
    };
    let mut candidate = base.clone();
    let mut suffix = 2usize;
    while existing.iter().any(|profile| profile.id == candidate) {
        candidate = format!("{base}-{suffix}");
        suffix += 1;
    }
    Ok(candidate)
}

fn confirm_delete(name: &str) -> io::Result<bool> {
    print!("Delete SSH profile '{name}'? [y/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn import_default_ssh_config(
    profiles: &mut Vec<SessionProfile>,
    workspace: &mut WorkspaceStore,
    config_path: &Path,
) -> Result<usize, Box<dyn Error>> {
    const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;
    let config = match fs::File::open(config_path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    let mut input = String::new();
    config
        .take(MAX_CONFIG_BYTES + 1)
        .read_to_string(&mut input)?;
    if input.len() as u64 > MAX_CONFIG_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "SSH config exceeds 4 MiB").into());
    }
    let mut imported = import_openssh_profiles(&input);
    let default_user = env::var("USER")
        .or_else(|_| env::var("USERNAME"))
        .unwrap_or_default();
    for profile in &mut imported {
        if profile.username.is_empty() {
            profile.username = default_user.clone();
        }
    }
    let (merged, conflicts) = merge_imported_profiles(profiles, imported);
    let mut settings = workspace.document().settings.clone();
    settings.ssh_config_auto_loaded = true;
    if merged != *profiles || settings != workspace.document().settings {
        workspace.replace(merged.clone(), settings)?;
        *profiles = merged;
    }
    Ok(conflicts)
}

fn connect_and_open_shell(
    profile: &SessionProfile,
    profiles: &mut Vec<SessionProfile>,
    workspace: &mut WorkspaceStore,
    storage: &SecureStorageManager<OsKeyring>,
    known_hosts: &KnownHostsStore,
    runtime_sessions: &mut RuntimeSessionManager,
    runtime_host: &mut RuntimeSessionHost,
    open_runtime_sessions: &mut bool,
    reconnect_id: Option<String>,
) -> Result<(), Box<dyn Error>> {
    let runtime_id = if let Some(id) = reconnect_id {
        runtime_sessions.begin_reconnect(&id)?;
        id
    } else {
        let id = new_runtime_session_id(&profile.id)?;
        runtime_sessions.begin(id.clone(), profile.id.clone(), profile.name.clone())?;
        id
    };
    let connection = match connect_with_host_key_approval(profile, profiles, storage, known_hosts)
    {
        Ok(connection) => connection,
        Err(error) => {
            runtime_sessions.mark_connect_failed(&runtime_id, current_unix_timestamp()?)?;
            return Err(error);
        }
    };
    if let Err(error) = record_profile_launch(profile, profiles, workspace) {
        runtime_sessions.mark_connect_failed(&runtime_id, current_unix_timestamp()?)?;
        return Err(error);
    }
    let (columns, rows) = match crossterm::terminal::size() {
        Ok(size) => size,
        Err(error) => {
            runtime_sessions.mark_connect_failed(&runtime_id, current_unix_timestamp()?)?;
            return Err(error.into());
        }
    };
    if let Err(error) = runtime_host.start_shell(
        runtime_id.clone(),
        connection,
        TerminalSize {
            columns: u32::from(columns),
            rows: u32::from(rows),
        },
    ) {
        runtime_sessions.mark_connect_failed(&runtime_id, current_unix_timestamp()?)?;
        return Err(io::Error::other(format!("cannot start SSH shell: {error}")).into());
    }
    runtime_sessions.mark_connected(&runtime_id, current_unix_timestamp()?)?;
    println!(
        "Connected to {}. Press Ctrl+Shift+S to switch sessions or Ctrl+Shift+Q to detach.",
        profile.name
    );
    let terminal_result = ssh_terminal::run_ssh_terminal(runtime_host, &runtime_id);
    match terminal_result {
        Ok(ssh_terminal::SshTerminalExit::LocalDisconnect) => {
            println!("SSH shell remains connected. Select it in Runtime sessions to reattach.");
            Ok(())
        }
        Ok(ssh_terminal::SshTerminalExit::SwitchRequested) => {
            *open_runtime_sessions = true;
            Ok(())
        }
        Ok(ssh_terminal::SshTerminalExit::RemoteClosed) => {
            runtime_sessions.mark_disconnected(&runtime_id, current_unix_timestamp()?)?;
            println!("Remote SSH shell closed.");
            Ok(())
        }
        Err(error) => {
            if !runtime_host.session_ids().contains(&runtime_id.as_str()) {
                runtime_sessions.mark_disconnected(&runtime_id, current_unix_timestamp()?)?;
            }
            Err(error.into())
        }
    }
}

fn connect_and_open_sftp(
    profile: &SessionProfile,
    profiles: &mut Vec<SessionProfile>,
    workspace: &mut WorkspaceStore,
    storage: &SecureStorageManager<OsKeyring>,
    known_hosts: &KnownHostsStore,
    runtime_sessions: &mut RuntimeSessionManager,
    runtime_host: &mut RuntimeSessionHost,
    sftp_view_states: &mut BTreeMap<String, sftp_browser::SftpBrowserState>,
    open_runtime_sessions: &mut bool,
    reconnect_id: Option<String>,
) -> Result<(), Box<dyn Error>> {
    let runtime_id = if let Some(id) = reconnect_id {
        runtime_sessions.begin_reconnect(&id)?;
        id
    } else {
        let id = new_runtime_session_id(&profile.id)?;
        runtime_sessions.begin_with_protocol(
            id.clone(),
            profile.id.clone(),
            profile.name.clone(),
            RuntimeSessionProtocol::Sftp,
        )?;
        id
    };
    let connection = match connect_with_host_key_approval(profile, profiles, storage, known_hosts)
    {
        Ok(connection) => connection,
        Err(error) => {
            runtime_sessions.mark_connect_failed(&runtime_id, current_unix_timestamp()?)?;
            return Err(error);
        }
    };
    if let Err(error) = record_profile_launch(profile, profiles, workspace) {
        runtime_sessions.mark_connect_failed(&runtime_id, current_unix_timestamp()?)?;
        return Err(error);
    }
    if let Err(error) = runtime_host.start_sftp(runtime_id.clone(), connection) {
        runtime_sessions.mark_connect_failed(&runtime_id, current_unix_timestamp()?)?;
        return Err(io::Error::other(format!("cannot start SFTP runtime: {error}")).into());
    }
    runtime_sessions.mark_connected(&runtime_id, current_unix_timestamp()?)?;
    println!(
        "Connected to {}. Press Ctrl+Shift+S to switch sessions or q to detach.",
        profile.name
    );
    let view_state = sftp_view_states.entry(runtime_id.clone()).or_default();
    match sftp_browser::run(runtime_host, &runtime_id, view_state)? {
        sftp_browser::SftpBrowserExit::Detached => {
            println!("SFTP view detached. Select this session in Runtime sessions to reattach.");
        }
        sftp_browser::SftpBrowserExit::SwitchRequested => {
            *open_runtime_sessions = true;
        }
    }
    Ok(())
}

fn record_profile_launch(
    profile: &SessionProfile,
    profiles: &mut Vec<SessionProfile>,
    workspace: &mut WorkspaceStore,
) -> Result<(), Box<dyn Error>> {
    let launched_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs()
        .to_string();
    workspace.record_session_launch(&profile.id, &launched_at)?;
    *profiles = workspace.document().sessions.clone();
    Ok(())
}

fn format_utc_timestamp(timestamp: u64) -> String {
    let days = (timestamp / 86_400) as i64;
    let seconds = timestamp % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    let hour = seconds / 3_600;
    let minute = (seconds % 3_600) / 60;
    let second = seconds % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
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
            Err(SshConnectionError::Transport(SshTransportError::HostKeyTrustRequired(
                observation,
            ))) => {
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
    #[test]
    fn formats_unix_timestamps_as_utc() {
        assert_eq!(super::format_utc_timestamp(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(
            super::format_utc_timestamp(1_797_206_400),
            "2026-12-14 00:00:00 UTC"
        );
    }

    use super::*;

    #[test]
    fn profile_ids_are_unique_and_stable() {
        let existing = vec![SessionProfile {
            id: "production".into(),
            ..SessionProfile::default()
        }];
        assert_eq!(
            unique_profile_id("Production", &existing).unwrap(),
            "production-2"
        );
        assert_eq!(
            unique_profile_id("Staging EU", &existing).unwrap(),
            "staging-eu"
        );
        assert_eq!(
            unique_profile_id("Рабочий сервер", &existing).unwrap(),
            "ssh-profile"
        );
    }

    #[test]
    fn profile_validation_rejects_invalid_host_and_port() {
        let mut profile = SessionProfile {
            name: "Production".into(),
            protocol_id: "ssh".into(),
            host: "bad host".into(),
            port: 22,
            username: "deploy".into(),
            ..SessionProfile::default()
        };
        assert!(validate_profile_fields(&profile).is_err());
        profile.host = "prod.example.net".into();
        profile.port = 0;
        assert!(validate_profile_fields(&profile).is_err());
    }

    #[test]
    fn profile_import_preserves_last_connected_timestamp() {
        let mut existing =
            import_openssh_profiles("Host prod\n HostName prod.example.net\n User deploy\n");
        existing[0].last_launched_at = Some("1797206400".into());
        let imported =
            import_openssh_profiles("Host prod\n HostName prod.example.net\n User deploy\n");
        let (merged, _) = merge_imported_profiles(&existing, imported);
        assert_eq!(merged[0].last_launched_at.as_deref(), Some("1797206400"));
    }

    #[test]
    fn startup_import_is_idempotent_and_refreshes_managed_endpoints() {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config");
        let mut workspace = WorkspaceStore::open(directory.path()).unwrap();
        let mut profiles = Vec::new();
        assert_eq!(
            import_default_ssh_config(&mut profiles, &mut workspace, &config).unwrap(),
            0
        );
        assert!(profiles.is_empty());
        fs::write(
            &config,
            "Host prod\n HostName first.example.net\n User deploy\n",
        )
        .unwrap();
        import_default_ssh_config(&mut profiles, &mut workspace, &config).unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].host, "first.example.net");
        fs::write(
            &config,
            "Host prod\n HostName second.example.net\n User deploy\n",
        )
        .unwrap();
        import_default_ssh_config(&mut profiles, &mut workspace, &config).unwrap();
        import_default_ssh_config(&mut profiles, &mut workspace, &config).unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].host, "second.example.net");
        assert!(workspace.document().settings.ssh_config_auto_loaded);
        let reopened = WorkspaceStore::open(directory.path()).unwrap();
        assert_eq!(reopened.document().sessions, profiles);
    }

}
