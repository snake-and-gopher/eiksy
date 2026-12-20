#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eiksy_core::{
    agent::{configure_provider, Agent, ProviderConfig, Target},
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
mod download;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, String>;
type Shared = Arc<Mutex<Desktop>>;
struct PendingHost {
    observation: HostKeyObservation,
    profile: SessionProfile,
    mode: String,
}
struct Desktop {
    app: AppWorkspace,
    host: RuntimeSessionHost,
    tabs: BTreeMap<String, (String, String)>,
    pending_host: Option<PendingHost>,
    chat: Agent,
    agents: BTreeMap<String, Agent>,
    next_id: u64,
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
                "last":p.last_launched_at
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
#[tauri::command]
async fn vault_lock(state: State<'_, Shared>) -> Result<Value> {
    work(&state, |d| {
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

fn connect(d: &mut Desktop, id: &str, mode: &str) -> Result<Value> {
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
async fn session_connect(state: State<'_, Shared>, id: String, mode: String) -> Result<Value> {
    work(&state, move |d| connect(d, &id, &mode)).await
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
        connect(d, &pending.profile.id, &pending.mode)
    })
    .await
}
#[tauri::command]
async fn session_close(state: State<'_, Shared>, id: String) -> Result<()> {
    work(&state, move |d| {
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
async fn ai_config(
    state: State<'_, Shared>,
    endpoint: String,
    model: String,
    cloud: bool,
    token: String,
) -> Result<()> {
    let token = Zeroizing::new(token.into_bytes());
    work(&state, move |d| {
        configure_provider(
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
) -> Result<eiksy_core::agent::AgentResponse> {
    work(&state, move |d| {
        if let Some(id) = session {
            let (profile_id, _) = d.tabs.get(&id).ok_or("session is not open")?;
            let target = Target::Ssh {
                profile_id: profile_id.clone(),
            };
            d.agents
                .entry(id)
                .or_default()
                .ask(&mut d.app, target, text)
        } else {
            d.chat.ask(&mut d.app, Target::Chat, text)
        }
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

fn main() {
    let app = match AppWorkspace::open() {
        Ok(app) => app,
        Err(error) => {
            eprintln!("Eiksy startup: {error}");
            std::process::exit(1);
        }
    };
    let desktop = Desktop {
        app,
        host: RuntimeSessionHost::new(),
        tabs: BTreeMap::new(),
        pending_host: None,
        chat: Agent::default(),
        agents: BTreeMap::new(),
        next_id: 0,
    };
    tauri::Builder::default()
        .manage(Arc::new(Mutex::new(desktop)))
        .invoke_handler(tauri::generate_handler![
            overview,
            vault_unlock,
            vault_lock,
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
            sftp_poll,
            ai_config,
            ai_ask,
            ai_decide,
            ai_snapshot,
            ai_reset
        ])
        .run(tauri::generate_context!())
        .expect("Eiksy desktop failed");
}
