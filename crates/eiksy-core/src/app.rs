//! Shared startup, workspace ownership, profile editing and credential boundary.
use crate::{
    master_password::PasswordKeyring,
    persistence::WorkspaceStore,
    sessions::SessionProfile,
    ssh_profiles::{
        import_openssh_profiles, merge_imported_profiles, resolve_ssh_route, CONFIG_MANAGED_OPTION,
        PROXY_JUMP_OPTION,
    },
    ssh_transport::KnownHostsStore,
    vault::SecureStorageManager,
};
use fs2::FileExt;
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};
pub type AppResult<T> = Result<T, Box<dyn std::error::Error>>;

pub struct AppPaths {
    pub data_dir: PathBuf,
    pub ssh_config: PathBuf,
}
impl AppPaths {
    pub fn discover() -> io::Result<Self> {
        let home = env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("home directory unavailable"))?;
        #[cfg(windows)]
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
    /// Hold for the entire lifetime of a workspace writer. Prevent two unlocked
    /// processes from overwriting each other's profiles or encrypted records.
    pub fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.data_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.data_dir, fs::Permissions::from_mode(0o700))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.data_dir.join("workspace.lock"))?;
        FileExt::try_lock_exclusive(&file)
            .map_err(|_| io::Error::other("Eiksy workspace is already open in another process"))?;
        Ok(file)
    }
}

pub fn refresh_profiles(
    profiles: &mut Vec<SessionProfile>,
    workspace: &mut WorkspaceStore,
    path: &Path,
) -> AppResult<usize> {
    const MAX: u64 = 4 * 1024 * 1024;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    let mut input = String::new();
    file.take(MAX + 1).read_to_string(&mut input)?;
    if input.len() as u64 > MAX {
        return Err(io::Error::other("SSH config exceeds 4 MiB").into());
    }
    let mut imported = import_openssh_profiles(&input);
    let username = env::var("USER")
        .or_else(|_| env::var("USERNAME"))
        .unwrap_or_default();
    for profile in &mut imported {
        if profile.username.is_empty() {
            profile.username = username.clone();
        }
    }
    let (merged, conflicts) = merge_imported_profiles(profiles, imported);
    let mut settings = workspace.document().settings.clone();
    settings.ssh_config_auto_loaded = true;
    if *profiles != merged || settings != workspace.document().settings {
        workspace.replace(merged.clone(), settings)?;
        *profiles = merged;
    }
    Ok(conflicts)
}

pub struct AppWorkspace {
    pub workspace: WorkspaceStore,
    pub storage: SecureStorageManager<PasswordKeyring>,
    pub known_hosts: KnownHostsStore,
    pub data_dir: PathBuf,
    pub startup_notice: String,
    _lock: File,
}
impl AppWorkspace {
    pub fn open() -> AppResult<Self> {
        let paths = AppPaths::discover()?;
        let lock = paths.lock()?;
        let mut workspace = WorkspaceStore::open(&paths.data_dir)?;
        workspace.save()?;
        let mut profiles = workspace.document().sessions.clone();
        let startup_notice =
            match refresh_profiles(&mut profiles, &mut workspace, &paths.ssh_config) {
                Ok(0) => String::new(),
                Ok(count) => format!("{count} SSH config conflicts retained"),
                Err(error) => format!("SSH config refresh failed: {error}"),
            };
        let storage = SecureStorageManager::new(&paths.data_dir, PasswordKeyring::default());
        let known_hosts = KnownHostsStore::new(paths.data_dir.join("known_hosts"));
        Ok(Self {
            workspace,
            storage,
            known_hosts,
            data_dir: paths.data_dir,
            startup_notice,
            _lock: lock,
        })
    }
}

/// A UI cannot alter opaque credential references. Endpoint changes with saved
/// credentials are disallowed until the user clears the authentication selection.
pub fn save_profile(
    workspace: &mut WorkspaceStore,
    id: Option<&str>,
    name: String,
    host: String,
    port: u16,
    username: String,
    jump: Option<String>,
) -> AppResult<String> {
    if name.trim().is_empty()
        || name.len() > 256
        || name.chars().any(char::is_control)
        || host.is_empty()
        || host.len() > 253
        || host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '/')
        || username.is_empty()
        || username.len() > 256
        || username
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
        || port == 0
    {
        return Err(io::Error::other("invalid SSH profile fields").into());
    }
    let mut profiles = workspace.document().sessions.clone();
    let existing = match id {
        Some(id) => Some(
            profiles
                .iter()
                .position(|p| p.id == id)
                .ok_or_else(|| io::Error::other("profile not found"))?,
        ),
        None => None,
    };
    let mut profile = existing
        .map(|i| profiles[i].clone())
        .unwrap_or_else(|| SessionProfile {
            id: format!("profile-{:032x}", rand::random::<u128>()),
            protocol_id: "ssh".into(),
            ..Default::default()
        });
    if profile.secret_ref.is_some()
        && (profile.host != host || profile.port != port || profile.username != username)
    {
        return Err(
            io::Error::other("clear saved authentication before changing the endpoint").into(),
        );
    }
    profile.name = name;
    profile.host = host;
    profile.port = port;
    profile.username = username;
    profile.options.remove(CONFIG_MANAGED_OPTION);
    match jump.filter(|j| !j.is_empty()) {
        Some(jump) => {
            profile.options.insert(PROXY_JUMP_OPTION.into(), jump);
        }
        None => {
            profile.options.remove(PROXY_JUMP_OPTION);
        }
    }
    let id = profile.id.clone();
    match existing {
        Some(i) => profiles[i] = profile.clone(),
        None => profiles.push(profile.clone()),
    }
    resolve_ssh_route(&profile, &profiles)?;
    let settings = workspace.document().settings.clone();
    workspace.replace(profiles, settings)?;
    Ok(id)
}

pub fn delete_profile(workspace: &mut WorkspaceStore, id: &str) -> AppResult<()> {
    let mut profiles = workspace.document().sessions.clone();
    if profiles.iter().any(|p| {
        p.options
            .get(PROXY_JUMP_OPTION)
            .is_some_and(|v| v.split(',').any(|part| part.trim() == id))
    }) {
        return Err(io::Error::other("profile is used as a jump host").into());
    }
    profiles.retain(|p| p.id != id);
    let settings = workspace.document().settings.clone();
    workspace.replace(profiles, settings)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_lock_prevents_concurrent_writers() {
        let temp = tempfile::tempdir().unwrap();
        let paths = AppPaths {
            data_dir: temp.path().to_owned(),
            ssh_config: temp.path().join("config"),
        };
        let lock = paths.lock().unwrap();
        assert!(paths.lock().is_err());
        drop(lock);
        assert!(paths.lock().is_ok());
    }

    #[test]
    fn jump_profile_cannot_be_deleted_until_detached() {
        let temp = tempfile::tempdir().unwrap();
        let mut workspace =
            WorkspaceStore::create(temp.path(), vec![], Default::default()).unwrap();
        let mut create = |name: &str, jump| {
            save_profile(
                &mut workspace,
                None,
                name.into(),
                name.into(),
                22,
                "user".into(),
                jump,
            )
            .unwrap()
        };
        let jump = create("gateway", None);
        let target = create("target", Some(jump.clone()));
        assert!(delete_profile(&mut workspace, &jump).is_err());
        assert_eq!(workspace.document().sessions.len(), 2);
        delete_profile(&mut workspace, &target).unwrap();
        delete_profile(&mut workspace, &jump).unwrap();
        assert!(workspace.document().sessions.is_empty());
    }

    #[test]
    fn edit_cannot_rebind_saved_credentials() {
        let temp = tempfile::tempdir().unwrap();
        let original = SessionProfile {
            id: "p".into(),
            protocol_id: "ssh".into(),
            host: "old.example".into(),
            username: "user".into(),
            port: 22,
            authentication_method: crate::sessions::SshAuthenticationMethod::Password,
            secret_ref: Some("ssh:password".into()),
            ..Default::default()
        };
        let mut workspace =
            WorkspaceStore::create(temp.path(), vec![original], Default::default()).unwrap();
        assert!(save_profile(
            &mut workspace,
            Some("p"),
            "Example".into(),
            "new.example".into(),
            22,
            "user".into(),
            None
        )
        .is_err());
        assert_eq!(workspace.document().sessions[0].host, "old.example");
    }
}
