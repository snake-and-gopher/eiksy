//! Console presentation for the shared profile credential service.
use eiksy_core::{
    master_password::PasswordKeyring,
    persistence::WorkspaceStore,
    profile_credentials::{
        save_profile_authentication, ProfileAuthenticationInput, MAX_CREDENTIAL_BYTES,
    },
    sessions::{SessionProfile, SshAuthenticationMethod},
    vault::{SecureStorageManager, SecureStorageState},
};
use std::{
    env,
    error::Error,
    fs::File,
    io::{self, Read, Write},
    path::PathBuf,
};
use zeroize::Zeroizing;

pub(super) fn authentication_label(method: SshAuthenticationMethod) -> &'static str {
    match method {
        SshAuthenticationMethod::Agent => "Agent",
        SshAuthenticationMethod::Password => "Password",
        SshAuthenticationMethod::PrivateKey => "Private key",
        SshAuthenticationMethod::Gssapi => "Kerberos",
    }
}

pub(super) fn storage_label(state: SecureStorageState) -> &'static str {
    match state {
        SecureStorageState::Uninitialized => "not initialized",
        SecureStorageState::Locked => "locked",
        SecureStorageState::Unlocked => "unlocked",
    }
}

pub(super) fn toggle_storage(
    storage: &mut SecureStorageManager<PasswordKeyring>,
) -> Result<(), Box<dyn Error>> {
    if storage.state() == SecureStorageState::Unlocked {
        storage.lock();
        println!("Secure storage locked. Existing SSH connections remain connected.");
    } else {
        let setup = storage.password_setup_required()?;
        let password = prompt_secret(if setup {
            "Create master password (min 8 bytes): "
        } else {
            "Master password: "
        })?;
        if setup && prompt_secret("Confirm master password: ")?.as_slice() != password.as_slice() {
            return Err(io::Error::other("master passwords differ").into());
        }
        storage.unlock_with_password(password)?;
        println!("Secure storage unlocked.");
    }
    Ok(())
}

fn require_unlocked(storage: &SecureStorageManager<PasswordKeyring>) -> io::Result<()> {
    if storage.state() == SecureStorageState::Unlocked {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "secure storage is not unlocked; use U in the profiles menu first",
        ))
    }
}

fn prompt_secret(label: &str) -> io::Result<Zeroizing<Vec<u8>>> {
    // The platform-specific terminal password prompt does not echo characters.
    rpassword::prompt_password(label).map(|secret| Zeroizing::new(secret.into_bytes()))
}

fn read_private_key(path: PathBuf) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(Vec::new());
    File::open(path)?
        .take(MAX_CREDENTIAL_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > MAX_CREDENTIAL_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "private key must contain between 1 byte and 1 MiB",
        ));
    }
    Ok(bytes)
}

fn expand_home(value: &str) -> io::Result<PathBuf> {
    if let Some(relative) = value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        let home = env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home is unavailable"))?;
        Ok(PathBuf::from(home).join(relative))
    } else {
        Ok(PathBuf::from(value))
    }
}

pub(super) fn configure(
    profile: &SessionProfile,
    workspace: &mut WorkspaceStore,
    storage: &mut SecureStorageManager<PasswordKeyring>,
) -> Result<bool, Box<dyn Error>> {
    println!(
        "\nAuthentication for {} (current: {})",
        profile.name,
        authentication_label(profile.authentication_method)
    );
    print!("1 Agent  2 Password  3 Private key  4 Kerberos  [Enter cancels]: ");
    io::stdout().flush()?;
    let mut choice = String::new();
    io::stdin().read_line(&mut choice)?;
    let input = match choice.trim() {
        "" => return Ok(false),
        "1" => ProfileAuthenticationInput::Agent,
        "2" => {
            require_unlocked(storage)?;
            ProfileAuthenticationInput::Password(prompt_secret("SSH password: ")?)
        }
        "3" => {
            require_unlocked(storage)?;
            let suggested = profile
                .options
                .get("ssh.identity_file.0")
                .map(String::as_str)
                .unwrap_or("");
            let path = super::prompt_value("Private key file", suggested)?;
            let key = read_private_key(expand_home(&path)?)?;
            let passphrase = prompt_secret("Private key passphrase (Enter if unencrypted): ")?;
            ProfileAuthenticationInput::PrivateKey {
                key,
                passphrase: (!passphrase.is_empty()).then_some(passphrase),
            }
        }
        "4" => ProfileAuthenticationInput::Gssapi,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid authentication method",
            )
            .into());
        }
    };
    save_profile_authentication(workspace, storage, &profile.id, input)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_key_reader_enforces_nonempty_bounded_input() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("key");
        std::fs::write(&path, b"fake-private-key").unwrap();
        assert_eq!(
            read_private_key(path.clone()).unwrap().as_slice(),
            b"fake-private-key"
        );
        std::fs::write(&path, vec![b'a'; MAX_CREDENTIAL_BYTES + 1]).unwrap();
        assert!(read_private_key(path.clone()).is_err());
        std::fs::write(&path, b"").unwrap();
        assert!(read_private_key(path).is_err());
    }
}
