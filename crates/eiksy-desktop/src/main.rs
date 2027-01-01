#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eiksy_core::{
    agent::{provider_settings, update_provider, Agent, ProviderConfig, Target},
    app::{delete_profile, save_profile, AppWorkspace},
    profile_credentials::{
        save_profile_authentication, ProfileAuthenticationInput, MAX_CREDENTIAL_BYTES,
    },
    runtime_host::RuntimeSessionHost,
    runtime_sftp::RuntimeSftpEvent,
    sessions::SessionProfile,
    ssh_connection::{connect_ssh_profile, SshConnectionError},
    ssh_shell::{SshShellEvent, TerminalSize},
    ssh_transport::{HostKeyObservation, SshTransportError},
    vault::SecureStorageState,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{Manager, State};
mod database;
mod download;
mod forwarding;
mod logs;
mod sync;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, String>;
type Shared = Arc<Mutex<Desktop>>;
struct PendingHost {
    observation: HostKeyObservation,
    profile: SessionProfile,
    mode: String,
    anchor: Option<String>,
}
struct Desktop {
    app: AppWorkspace,
    host: RuntimeSessionHost,
    tabs: BTreeMap<String, (String, String)>,
    pending_host: Option<PendingHost>,
    chat: Agent,
    agents: BTreeMap<String, Agent>,
    forwards: BTreeMap<u16, forwarding::Rule>,
    next_id: u64,
}

impl Desktop {
    fn new(app: AppWorkspace) -> Self {
        Self {
            app,
            host: RuntimeSessionHost::new(),
            tabs: BTreeMap::new(),
            pending_host: None,
            chat: Agent::default(),
            agents: BTreeMap::new(),
            forwards: BTreeMap::new(),
            next_id: 0,
        }
    }
}
fn msg(error: impl std::fmt::Display) -> String {
    error.to_string()
}
async fn work<T: Send + 'static>(
    state: &State<'_, Shared>,
    f: impl FnOnce(&mut Desktop) -> Result<T> + Send + 'static,
) -> Result<T> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut desktop = state.lock().map_err(|_| "application state unavailable")?;
        f(&mut desktop)
    })
    .await
    .map_err(|_| "application worker failed")?
}
fn profiles(d: &Desktop) -> Vec<Value> {
    d.app
        .workspace
        .document()
        .sessions
        .iter()
        .map(|p| {
            json!({
                "id":p.id,"name":p.name,"host":p.host,"port":p.port,"username":p.username,
                "authentication":p.authentication_method,"jump":p.options.get("ssh.proxy_jump"),
                "hasPassphrase":p.private_key_passphrase_ref.is_some(),"identity":p.options.get("ssh.identity_file.0"), "fileKey":p.authentication_method==eiksy_core::sessions::SshAuthenticationMethod::PrivateKey && p.secret_ref.is_none(), "last":p.last_launched_at
            })
        })
        .collect()
}
fn status(d: &Desktop) -> Value {
    json!({"profiles":profiles(d),"storage":match d.app.storage.state() {
        SecureStorageState::Uninitialized => "uninitialized", SecureStorageState::Locked => "locked", SecureStorageState::Unlocked => "unlocked"
    },"notice":d.app.startup_notice,"setup":d.app.storage.password_setup_required().ok(),"history":d.app.workspace.document().history})
}
#[tauri::command]
async fn overview(state: State<'_, Shared>) -> Result<Value> {
    work(&state, |d| Ok(status(d))).await
}
#[tauri::command]
async fn vault_unlock(
    state: State<'_, Shared>,
    password: String,
    confirmation: String,
) -> Result<Value> {
    let password = Zeroizing::new(password.into_bytes());
    let confirmation = Zeroizing::new(confirmation.into_bytes());
    if !(8..=1024).contains(&password.len()) {
        return Err("Master password must contain 8 to 1024 bytes.".into());
    }
    work(&state, move |d| {
        if d.app.storage.password_setup_required().map_err(msg)?
            && password.as_slice() != confirmation.as_slice()
        {
            return Err("master passwords differ".into());
        }
        d.app.storage.unlock_with_password(password).map_err(msg)?;
        Ok(status(d))
    })
    .await
}
/// Store the desktop layout separately from credentials and connection profiles.
#[tauri::command]
async fn session_layout(state: State<'_, Shared>, layout: Option<String>) -> Result<String> {
    const KEY: &str = "desktop:session-layout-v1";
    work(&state, move |d| {
        if let Some(data) = layout {
            if data.len() > 262144
                || !serde_json::from_str::<Value>(&data).is_ok_and(|v| v.is_object())
            {
                return Err("Invalid or oversized session layout".into());
            }
            d.app
                .storage
                .set_secret(KEY, data.as_bytes())
                .map_err(msg)?;
            return Ok(data);
        }
        match d.app.storage.get_secret(KEY).map_err(msg)? {
            Some(bytes) => String::from_utf8(bytes.to_vec()).map_err(msg),
            None => Ok("{}".into()),
        }
    })
    .await
}

#[tauri::command]
async fn vault_lock(state: State<'_, Shared>) -> Result<Value> {
    work(&state, |d| {
        d.forwards.clear();
        d.app.storage.lock();
        d.chat.clear();
        d.agents.clear();
        d.pending_host = None;
        Ok(status(d))
    })
    .await
}
#[tauri::command]
async fn profile_save(
    state: State<'_, Shared>,
    id: Option<String>,
    name: String,
    host: String,
    port: u16,
    username: String,
    jump: Option<String>,
) -> Result<String> {
    work(&state, move |d| {
        if let Some(id) = id.as_ref() {
            if d.tabs.values().any(|(profile, _)| profile == id) {
                return Err("close active profile tabs before editing".into());
            }
        }
        let saved_id = save_profile(
            &mut d.app.workspace,
            id.as_deref(),
            name,
            host,
            port,
            username,
            jump,
        )
        .map_err(msg)?;
        d.pending_host = None;
        Ok(saved_id)
    })
    .await
}
#[tauri::command]
async fn profile_remove(state: State<'_, Shared>, id: String) -> Result<Value> {
    work(&state, move |d| {
        if d.tabs.values().any(|(profile, _)| profile == &id) {
            return Err("close active profile tabs first".into());
        }
        delete_profile(&mut d.app.workspace, &id).map_err(msg)?;
        d.pending_host = None;
        Ok(status(d))
    })
    .await
}
#[tauri::command]
async fn profile_auth(
    state: State<'_, Shared>,
    id: String,
    method: String,
    secret: String,
    passphrase: String,
) -> Result<Value> {
    let secret = Zeroizing::new(secret.into_bytes());
    let passphrase = Zeroizing::new(passphrase.into_bytes());
    work(&state, move |d| {
        if d.tabs.values().any(|(profile, _)| profile == &id) {
            return Err("close active profile tabs before changing authentication".into());
        }
        let auth = match method.as_str() {
            "agent" => ProfileAuthenticationInput::Agent,
            "gssapi" => ProfileAuthenticationInput::Gssapi,
            "password" => ProfileAuthenticationInput::Password(secret),
            "identity_file" => ProfileAuthenticationInput::IdentityFile(
                (!passphrase.is_empty()).then_some(passphrase),
            ),
            "private_key" => ProfileAuthenticationInput::PrivateKey {
                key: secret,
                passphrase: (!passphrase.is_empty()).then_some(passphrase),
            },
            _ => return Err("unsupported authentication method".into()),
        };
        save_profile_authentication(&mut d.app.workspace, &mut d.app.storage, &id, auth)
            .map_err(msg)?;
        d.pending_host = None;
        Ok(status(d))
    })
    .await
}

fn connect(d: &mut Desktop, id: &str, mode: &str, anchor: Option<String>) -> Result<Value> {
    if let Some(key) = &anchor {
        let (owner, kind) = d.tabs.get(key).ok_or("Session closed")?;
        if owner != id || kind == mode {
            return Err("Invalid paired session".into());
        }
    }
    if !matches!(mode, "shell" | "sftp") {
        return Err("invalid session type".into());
    }
    if d.tabs.len() >= 32 {
        return Err("too many open sessions".into());
    }
    let profile = d
        .app
        .workspace
        .document()
        .sessions
        .iter()
        .find(|p| p.id == id)
        .cloned()
        .ok_or("profile not found")?;
    d.pending_host = None;
    let connection = match connect_ssh_profile(
        &profile,
        &d.app.workspace.document().sessions,
        &d.app.storage,
        &d.app.known_hosts,
        Duration::from_secs(10),
        Duration::from_secs(15),
    ) {
        Ok(connection) => connection,
        Err(SshConnectionError::Transport(SshTransportError::HostKeyTrustRequired(
            observation,
        ))) => {
            let result = json!({"trust":{"host":observation.host(),"port":observation.port(),"fingerprint":observation.fingerprint()}});
            d.pending_host = Some(PendingHost {
                observation,
                profile,
                mode: mode.into(),
                anchor,
            });
            return Ok(result);
        }
        Err(error) => return Err(msg(error)),
    };
    d.next_id = d.next_id.checked_add(1).ok_or("session ID exhausted")?;
    let session = format!("session-{}", d.next_id);
    if mode == "shell" {
        d.host
            .start_shell(
                &session,
                connection,
                TerminalSize {
                    columns: 80,
                    rows: 24,
                },
            )
            .map_err(msg)?;
        d.host.attach(&session).map_err(msg)?;
    } else {
        d.host.start_sftp(&session, connection).map_err(msg)?;
        d.host.attach_sftp(&session).map_err(msg)?;
    }
    d.tabs.insert(session.clone(), (id.into(), mode.into()));
    if anchor.is_some() {
        return Ok(json!({"session":session,"profile":profile.name,"mode":mode}));
    }
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(msg)?
        .as_secs()
        .to_string();
    let warning = d
        .app
        .workspace
        .record_session_launch(id, &timestamp)
        .err()
        .map(msg);
    Ok(json!({"session":session,"profile":profile.name,"mode":mode,"warning":warning}))
}
#[tauri::command]
async fn session_connect(
    state: State<'_, Shared>,
    id: String,
    mode: String,
    anchor: Option<String>,
) -> Result<Value> {
    work(&state, move |d| connect(d, &id, &mode, anchor)).await
}
#[tauri::command]
async fn approve_host(state: State<'_, Shared>, fingerprint: String, allow: bool) -> Result<Value> {
    work(&state, move |d| {
        let pending = d.pending_host.take().ok_or("host approval is stale")?;
        if pending.observation.fingerprint() != fingerprint {
            return Err("host approval is stale".into());
        }
        if !allow {
            return Ok(json!({"denied":true}));
        }
        if !d
            .app
            .workspace
            .document()
            .sessions
            .contains(&pending.profile)
        {
            return Err("profile changed; reconnect".into());
        }
        d.app.known_hosts.trust(pending.observation).map_err(msg)?;
        connect(d, &pending.profile.id, &pending.mode, pending.anchor)
    })
    .await
}
#[tauri::command]
async fn session_close(state: State<'_, Shared>, id: String) -> Result<()> {
    work(&state, move |d| {
        d.forwards.retain(|_, rule| rule.session != id);
        d.tabs.remove(&id);
        d.agents.remove(&id);
        d.host.close_session(&id).map_err(msg)
    })
    .await
}
#[tauri::command]
async fn shell_input(state: State<'_, Shared>, id: String, data: String) -> Result<()> {
    work(&state, move |d| {
        d.host.send_input(&id, data.as_bytes()).map_err(msg)
    })
    .await
}
#[tauri::command]
async fn shell_resize(state: State<'_, Shared>, id: String, columns: u32, rows: u32) -> Result<()> {
    work(&state, move |d| {
        d.host
            .resize(&id, TerminalSize { columns, rows })
            .map_err(msg)
    })
    .await
}
#[tauri::command]
async fn shell_poll(state: State<'_, Shared>, id: String) -> Result<Vec<Value>> {
    work(&state, move |d| {
        let mut output = Vec::new();
        for _ in 0..32 {
            let Some(event) = d.host.try_recv_event(&id).map_err(msg)? else {
                break;
            };
            output.push(match event {
                SshShellEvent::Started => json!({"kind":"started"}),
                SshShellEvent::Output(bytes) => json!({"kind":"output","bytes":bytes}),
                SshShellEvent::OutputTruncated => {
                    json!({"kind":"notice","text":"Terminal output truncated"})
                }
                SshShellEvent::Exited { status } => json!({"kind":"closed","status":status}),
                SshShellEvent::Failed(error) => {
                    json!({"kind":"closed","error":format!("{error:?}")})
                }
            });
        }
        Ok(output)
    })
    .await
}
#[tauri::command]
async fn sftp_list(state: State<'_, Shared>, id: String, path: String) -> Result<()> {
    work(&state, move |d| {
        d.host.sftp_list_directory(&id, path).map_err(msg)
    })
    .await
}
#[tauri::command]
async fn sftp_download(state: State<'_, Shared>, id: String, path: String) -> Result<()> {
    work(&state, move |d| {
        d.host.sftp_download(&id, path).map_err(msg)
    })
    .await
}
#[tauri::command]
async fn sftp_upload(
    state: State<'_, Shared>,
    id: String,
    path: String,
    bytes: Vec<u8>,
) -> Result<()> {
    work(&state, move |d| {
        if bytes.len() > 16 * MAX_CREDENTIAL_BYTES {
            return Err("upload exceeds 16 MiB".into());
        }
        d.host.sftp_upload(&id, path, bytes).map_err(msg)
    })
    .await
}
#[tauri::command]
async fn sftp_text(
    state: State<'_, Shared>,
    id: String,
    path: String,
    content: Option<String>,
    original: Option<String>,
) -> Result<String> {
    if content
        .iter()
        .chain(original.iter())
        .any(|t| t.len() > 1024 * 1024 || t.contains('\0'))
    {
        return Err("Editor accepts UTF-8 text up to 1 MiB.".into());
    }
    let rx = work(&state, move |d| {
        d.host
            .require_sftp_attached(&id)
            .map_err(msg)?
            .edit(path, content, original)
            .map_err(msg)
    })
    .await?;
    tauri::async_runtime::spawn_blocking(move || {
        rx.recv().map_err(|_| "SFTP session closed".to_string())?
    })
    .await
    .map_err(msg)?
}
#[tauri::command]
async fn sftp_poll(
    app: tauri::AppHandle,
    state: State<'_, Shared>,
    id: String,
) -> Result<Option<Value>> {
    let event = work(&state, move |d| {
        d.host.sftp_try_recv_event(&id).map_err(msg)
    })
    .await?;
    let Some(event) = event else {
        return Ok(None);
    };
    Ok(Some(match event {
        RuntimeSftpEvent::Directory { path, entries } => {
            json!({"kind":"directory","path":path,"entries":entries.into_iter().map(|entry|json!({"name":entry.name,"dir":entry.is_directory,"size":entry.size})).collect::<Vec<_>>()})
        }
        RuntimeSftpEvent::Downloaded { remote, bytes } => {
            let dir = app
                .path()
                .download_dir()
                .or_else(|_| app.path().home_dir().map(|home| home.join("Downloads")))
                .map_err(msg)?;
            let path =
                tauri::async_runtime::spawn_blocking(move || download::save(&dir, &remote, &bytes))
                    .await
                    .map_err(msg)?
                    .map_err(|e| format!("Could not save download: {e}"))?;
            json!({"kind":"downloaded","path":path.to_string_lossy()})
        }
        RuntimeSftpEvent::Uploaded { remote } => json!({"kind":"uploaded","remote":remote}),
        RuntimeSftpEvent::Failed { operation, message } => {
            json!({"kind":"failed","operation":operation,"message":message})
        }
    }))
}
#[tauri::command]
async fn ai_settings(state: State<'_, Shared>) -> Result<Option<ProviderConfig>> {
    work(&state, |d| provider_settings(&d.app)).await
}

#[tauri::command]
async fn port_rules(
    state: State<'_, Shared>,
    session: String,
    port: Option<u16>,
    action: String,
    target: Option<(String, u16)>,
) -> Result<Vec<Value>> {
    let shared = state.inner().clone();
    work(&state,move |d|{
        if !d.tabs.contains_key(&session){return Err("Open a session first".into())}
        match action.as_str(){
            "start"=>{
                let port=port.ok_or("Missing port")?;
                if d.forwards.contains_key(&port){return Err("Port already forwarded".into())}
                if d.forwards.len()>=16{return Err("Too many forwarding rules".into())}
                let rule=forwarding::Rule::start(&shared,session.clone(),port,target)?;
                d.forwards.insert(port,rule);
            }
            "stop"=>{
                let port=port.ok_or("Missing port")?;
                if d.forwards.get(&port).is_some_and(|r|r.session==session){d.forwards.remove(&port);}
            }
            "list"=>{},
            _=>return Err("Unknown forwarding action".into())
        }
        Ok(d.forwards.iter().filter(|(_,r)|r.session==session).map(|(port,r)|json!({"port":port,"target":r.target,"error":r.error.lock().ok().and_then(|e|e.clone())})).collect())
    }).await
}
#[tauri::command]
async fn ai_config(
    state: State<'_, Shared>,
    endpoint: String,
    model: String,
    cloud: bool,
    token: Option<String>,
) -> Result<()> {
    let token = token.map(|t| Zeroizing::new(t.into_bytes()));
    work(&state, move |d| {
        update_provider(
            &mut d.app,
            ProviderConfig {
                endpoint,
                model,
                cloud,
            },
            token,
        )?;
        d.chat.clear();
        d.agents.clear();
        Ok(())
    })
    .await
}
#[tauri::command]
async fn ai_ask(
    state: State<'_, Shared>,
    session: Option<String>,
    text: String,
    diagnostic: Option<String>,
    reviewed: Option<bool>,
    terminal: Option<String>,
) -> Result<eiksy_core::agent::AgentResponse> {
    work(&state, move |d| {
        if let Some(id) = session {
            let (profile_id, _) = d.tabs.get(&id).ok_or("session is not open")?;
            let target = Target::Ssh {
                profile_id: profile_id.clone(),
            };
            let agent = d.agents.entry(id).or_default();
            agent.enable_file_proposals();
            if let Some(excerpt) = terminal {
                return agent.analyze_terminal(&mut d.app, target, text, excerpt);
            }
            match diagnostic {
                Some(key) => {
                    agent.continue_diagnostic(&mut d.app, target, &key, reviewed.unwrap_or(false))
                }
                None => agent.ask(&mut d.app, target, text),
            }
        } else {
            d.chat.ask(&mut d.app, Target::Chat, text)
        }
    })
    .await
}
#[tauri::command]
async fn ai_permissions(
    state: State<'_, Shared>,
    session: String,
    change: Option<(String, String)>,
    limits: Option<eiksy_core::agent::Limits>,
) -> Result<serde_json::Value> {
    work(&state, move |d| {
        let (profile_id, _) = d.tabs.get(&session).ok_or("session is not open")?;
        let target = Target::Ssh {
            profile_id: profile_id.clone(),
        };
        let agent = d.agents.entry(session).or_default();
        agent.restore(&d.app, &target)?;
        if let Some(limits)=limits{agent.set_limits(limits)?;}
        if let Some((name, mode)) = change {
            agent.set_permission(&mut d.app, target, name, &mode)?;
        }
        Ok(serde_json::json!({"tools":agent.permissions(),"pending":agent.snapshot().pending,"limits":agent.snapshot().limits}))
    })
    .await
}
#[tauri::command]
async fn ai_decide(
    state: State<'_, Shared>,
    session: String,
    id: String,
    decision: String,
) -> Result<eiksy_core::agent::AgentResponse> {
    work(&state, move |d| {
        if !d.tabs.contains_key(&session) {
            return Err("session is not open".into());
        }
        d.agents
            .get_mut(&session)
            .ok_or("agent not started")?
            .decide(&mut d.app, &id, &decision)
    })
    .await
}
#[tauri::command]
async fn ai_snapshot(
    state: State<'_, Shared>,
    session: Option<String>,
) -> Result<eiksy_core::agent::AgentResponse> {
    work(&state, move |d| {
        if let Some(id) = session {
            let (profile_id, _) = d.tabs.get(&id).ok_or("session is not open")?;
            let agent = d.agents.entry(id).or_default();
            agent.restore(
                &d.app,
                &Target::Ssh {
                    profile_id: profile_id.clone(),
                },
            )?;
            Ok(agent.snapshot())
        } else {
            d.chat.restore(&d.app, &Target::Chat)?;
            Ok(d.chat.snapshot())
        }
    })
    .await
}
#[tauri::command]
async fn ai_reset(state: State<'_, Shared>, session: Option<String>) -> Result<()> {
    work(&state, move |d| {
        if let Some(id) = session {
            let (profile_id, _) = d.tabs.get(&id).ok_or("session is not open")?;
            d.agents.entry(id).or_default().reset_history(
                &mut d.app,
                &Target::Ssh {
                    profile_id: profile_id.clone(),
                },
            )?;
        } else {
            d.chat.reset_history(&mut d.app, &Target::Chat)?;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
fn open_project() -> std::result::Result<(), String> {
    const PROJECT: &str = "https://github.com/snake-and-gopher/eiksy";
    #[cfg(target_os = "windows")]
    let mut browser = {
        let mut command = std::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "macos")]
    let mut browser = std::process::Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut browser = std::process::Command::new("xdg-open");
    let mut child = browser.arg(PROJECT).spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn main() {
    let app = match AppWorkspace::open() {
        Ok(app) => app,
        Err(error) => {
            eprintln!("Eiksy startup: {error}");
            std::process::exit(1);
        }
    };
    let desktop = Desktop::new(app);
    tauri::Builder::default()
        .manage(Arc::new(Mutex::new(desktop)))
        .invoke_handler(tauri::generate_handler![
            logs::log_sources,
            logs::change_log_source,
            logs::analyze_logs,
            logs::read_syslog,
            logs::search_elastic,
            open_project,
            database::execute_database,
            database::database_profiles,
            database::database_save,
            database::database_remove,
            database::ask_database,
            overview,
            vault_unlock,
            vault_lock,
            session_layout,
            sync::sync_request,
            profile_save,
            profile_remove,
            profile_auth,
            session_connect,
            approve_host,
            session_close,
            shell_input,
            shell_resize,
            shell_poll,
            sftp_list,
            sftp_download,
            sftp_upload,
            sftp_text,
            sftp_poll,
            port_rules,
            ai_settings,
            ai_config,
            ai_ask,
            ai_permissions,
            ai_decide,
            ai_snapshot,
            ai_reset
        ])
        .run(tauri::generate_context!())
        .expect("Eiksy desktop failed");
}
