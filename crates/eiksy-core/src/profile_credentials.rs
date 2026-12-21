//! Application service for changing saved SSH authentication without exposing secrets.
use crate::{
    persistence::{PersistenceError, WorkspaceStore},
    secure_storage::MasterKeyProvider,
    sessions::SshAuthenticationMethod,
    ssh_auth::{validate_ssh_profile, SshAuthenticationError},
    vault::{SecureStorageManager, SecureStorageManagerError},
};
use zeroize::Zeroizing;

pub const MAX_CREDENTIAL_BYTES: usize = 1024 * 1024;

/// One user-authorized credential change. Never log or serialize this input.
pub enum ProfileAuthenticationInput {
    IdentityFile(Option<Zeroizing<Vec<u8>>>),
    Agent,
    Gssapi,
    Password(Zeroizing<Vec<u8>>),
    PrivateKey {
        key: Zeroizing<Vec<u8>>,
        passphrase: Option<Zeroizing<Vec<u8>>>,
    },
}

#[derive(Debug)]
pub enum ProfileCredentialError {
    MissingProfile,
    InvalidCredential,
    Storage(SecureStorageManagerError),
    Profile(SshAuthenticationError),
    Workspace(PersistenceError),
}

impl std::fmt::Display for ProfileCredentialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingProfile => f.write_str("SSH profile not found"),
            Self::InvalidCredential => {
                f.write_str("credential must be non-empty UTF-8, at most 1 MiB, without NUL bytes")
            }
            Self::Storage(error) => write!(f, "credential storage: {error}"),
            Self::Profile(error) => write!(f, "{error}"),
            Self::Workspace(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ProfileCredentialError {}

fn valid_credential(value: &[u8]) -> bool {
    !value.is_empty()
        && value.len() <= MAX_CREDENTIAL_BYTES
        && !value.contains(&0)
        && std::str::from_utf8(value).is_ok()
}

fn stage_secret<K: MasterKeyProvider + Clone>(
    storage: &mut SecureStorageManager<K>,
    value: &[u8],
) -> Result<String, ProfileCredentialError> {
    // Fresh references never overwrite live credentials, including ones shared
    // by manually configured profiles. A failed workspace write cannot corrupt
    // the previous credential.
    let id = format!("ssh:managed:{:032x}", rand::random::<u128>());
    if storage
        .get_secret(&id)
        .map_err(ProfileCredentialError::Storage)?
        .is_some()
    {
        return Err(ProfileCredentialError::InvalidCredential);
    }
    storage
        .set_secret(&id, value)
        .map_err(ProfileCredentialError::Storage)?;
    Ok(id)
}

/// Save a credential selection. The encrypted records are written first; only
/// their opaque identifiers are committed to the workspace. Superseded records
/// are retained until a future explicit cleanup operation (other profiles may
/// reference them, and a workspace fsync failure can leave the commit ambiguous).
pub fn save_profile_authentication<K: MasterKeyProvider + Clone>(
    workspace: &mut WorkspaceStore,
    storage: &mut SecureStorageManager<K>,
    profile_id: &str,
    input: ProfileAuthenticationInput,
) -> Result<(), ProfileCredentialError> {
    let mut profiles = workspace.document().sessions.clone();
    let profile = profiles
        .iter_mut()
        .find(|profile| profile.id == profile_id && profile.protocol_id == "ssh")
        .ok_or(ProfileCredentialError::MissingProfile)?;

    match input {
        ProfileAuthenticationInput::IdentityFile(passphrase) => {
            if !profile.options.contains_key("ssh.identity_file.0")
                || passphrase.as_ref().is_some_and(|p| !valid_credential(p))
            {
                return Err(ProfileCredentialError::InvalidCredential);
            }
            profile.secret_ref = None;
            profile.private_key_passphrase_ref =
                passphrase.map(|p| stage_secret(storage, &p)).transpose()?;
            profile.authentication_method = SshAuthenticationMethod::PrivateKey;
            profile.options.remove(crate::ssh_profiles::AUTH_OVERRIDE);
        }
        ProfileAuthenticationInput::Agent => {
            profile.authentication_method = SshAuthenticationMethod::Agent;
            profile.secret_ref = None;
            profile.private_key_passphrase_ref = None;
        }
        ProfileAuthenticationInput::Gssapi => {
            profile.authentication_method = SshAuthenticationMethod::Gssapi;
            profile.secret_ref = None;
            profile.private_key_passphrase_ref = None;
        }
        ProfileAuthenticationInput::Password(password) => {
            if !valid_credential(&password) {
                return Err(ProfileCredentialError::InvalidCredential);
            }
            profile.secret_ref = Some(stage_secret(storage, &password)?);
            profile.private_key_passphrase_ref = None;
            profile.authentication_method = SshAuthenticationMethod::Password;
        }
        ProfileAuthenticationInput::PrivateKey { key, passphrase } => {
            if !valid_credential(&key)
                || passphrase
                    .as_ref()
                    .is_some_and(|value| !valid_credential(value))
            {
                return Err(ProfileCredentialError::InvalidCredential);
            }
            let key_ref = stage_secret(storage, &key)?;
            let passphrase_ref = match passphrase {
                Some(value) => match stage_secret(storage, &value) {
                    Ok(reference) => Some(reference),
                    Err(error) => {
                        // No workspace update has occurred yet.
                        let _ = storage.delete_secret(&key_ref);
                        return Err(error);
                    }
                },
                None => None,
            };
            profile.secret_ref = Some(key_ref);
            profile.private_key_passphrase_ref = passphrase_ref;
            profile.authentication_method = SshAuthenticationMethod::PrivateKey;
        }
    }
    if !(profile.authentication_method == SshAuthenticationMethod::PrivateKey
        && profile.secret_ref.is_none())
        && profile
            .options
            .contains_key(crate::ssh_profiles::CONFIG_MANAGED_OPTION)
    {
        profile
            .options
            .insert(crate::ssh_profiles::AUTH_OVERRIDE.into(), "true".into());
    }
    validate_ssh_profile(profile).map_err(ProfileCredentialError::Profile)?;
    let settings = workspace.document().settings.clone();
    workspace
        .replace(profiles, settings)
        .map_err(ProfileCredentialError::Workspace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        secure_storage::SecureStorageError, sessions::SessionProfile, settings::AppSettings,
        ssh_auth::resolve_ssh_authentication,
    };
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct TestKeyring(Arc<Mutex<Option<[u8; 32]>>>);

    impl MasterKeyProvider for TestKeyring {
        fn load_key(&self) -> Result<Zeroizing<[u8; 32]>, SecureStorageError> {
            self.0
                .lock()
                .unwrap()
                .as_ref()
                .copied()
                .map(Zeroizing::new)
                .ok_or(SecureStorageError::KeyringUnavailable)
        }

        fn store_key(&self, key: &[u8; 32]) -> Result<(), SecureStorageError> {
            *self.0.lock().unwrap() = Some(*key);
            Ok(())
        }

        fn delete_key(&self) -> Result<(), SecureStorageError> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    fn workspace(path: &std::path::Path) -> WorkspaceStore {
        WorkspaceStore::create(
            path,
            vec![SessionProfile {
                id: "sample".into(),
                name: "Sample".into(),
                protocol_id: "ssh".into(),
                ..SessionProfile::default()
            }],
            AppSettings::default(),
        )
        .unwrap()
    }

    #[test]
    fn imported_key_requires_storage_only_for_saved_passphrase() {
        let dir = tempfile::tempdir().unwrap();
        let profiles = crate::ssh_profiles::import_openssh_profiles(
            "Host sample\n User tester\n IdentityFile ~/.ssh/box",
        );
        let mut workspace =
            WorkspaceStore::create(dir.path(), profiles, AppSettings::default()).unwrap();
        let mut storage = SecureStorageManager::new(dir.path(), TestKeyring::default());
        resolve_ssh_authentication(&workspace.document().sessions[0], &storage).unwrap();
        storage.initialize().unwrap();
        for value in [Some(b"secret-passphrase".as_slice()), None] {
            save_profile_authentication(
                &mut workspace,
                &mut storage,
                "sample",
                ProfileAuthenticationInput::IdentityFile(value.map(|v| Zeroizing::new(v.to_vec()))),
            )
            .unwrap();
            let saved = WorkspaceStore::open(dir.path()).unwrap();
            let profile = &saved.document().sessions[0];
            assert!(profile.secret_ref.is_none());
            let resolved = resolve_ssh_authentication(profile, &storage).unwrap();
            assert_eq!(resolved.private_key_passphrase_bytes(), value);
            assert!(!std::fs::read_to_string(saved.file_path())
                .unwrap()
                .contains("secret-passphrase"));
        }
    }

    #[test]
    fn saves_password_and_key_passphrase_only_in_vault() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = workspace(dir.path());
        let mut storage = SecureStorageManager::new(dir.path(), TestKeyring::default());
        storage.initialize().unwrap();
        save_profile_authentication(
            &mut workspace,
            &mut storage,
            "sample",
            ProfileAuthenticationInput::Password(Zeroizing::new(b"secret-password".to_vec())),
        )
        .unwrap();
        let previous = workspace.document().sessions[0].clone();
        let resolved = resolve_ssh_authentication(&previous, &storage).unwrap();
        assert_eq!(
            resolved.password_bytes(),
            Some(b"secret-password".as_slice())
        );
        save_profile_authentication(
            &mut workspace,
            &mut storage,
            "sample",
            ProfileAuthenticationInput::PrivateKey {
                key: Zeroizing::new(b"fake-key-content".to_vec()),
                passphrase: Some(Zeroizing::new(b"secret-passphrase".to_vec())),
            },
        )
        .unwrap();
        let saved = WorkspaceStore::open(dir.path()).unwrap();
        let profile = &saved.document().sessions[0];
        assert_ne!(profile.secret_ref, previous.secret_ref);
        let resolved = resolve_ssh_authentication(profile, &storage).unwrap();
        assert_eq!(
            resolved.private_key_bytes(),
            Some(b"fake-key-content".as_slice())
        );
        assert_eq!(
            resolved.private_key_passphrase_bytes(),
            Some(b"secret-passphrase".as_slice())
        );
        let json = std::fs::read_to_string(saved.file_path()).unwrap();
        for secret in ["secret-password", "fake-key-content", "secret-passphrase"] {
            assert!(!json.contains(secret));
        }
    }

    #[test]
    fn locked_storage_refuses_secret_changes_but_allows_kerberos() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = workspace(dir.path());
        let mut storage = SecureStorageManager::new(dir.path(), TestKeyring::default());
        let result = save_profile_authentication(
            &mut workspace,
            &mut storage,
            "sample",
            ProfileAuthenticationInput::Password(Zeroizing::new(b"secret".to_vec())),
        );
        assert!(matches!(
            result,
            Err(ProfileCredentialError::Storage(
                SecureStorageManagerError::Locked
            ))
        ));
        assert_eq!(
            workspace.document().sessions[0].authentication_method,
            SshAuthenticationMethod::Agent
        );
        save_profile_authentication(
            &mut workspace,
            &mut storage,
            "sample",
            ProfileAuthenticationInput::Gssapi,
        )
        .unwrap();
        assert_eq!(
            workspace.document().sessions[0].authentication_method,
            SshAuthenticationMethod::Gssapi
        );
        assert!(workspace.document().sessions[0].secret_ref.is_none());
        assert!(!dir.path().join("secrets.v1").exists());
    }

    #[test]
    fn rejects_empty_invalid_and_oversized_credentials() {
        assert!(!valid_credential(b""));
        assert!(!valid_credential(b"a\0b"));
        assert!(!valid_credential(&[0xff]));
        assert!(!valid_credential(&vec![b'a'; MAX_CREDENTIAL_BYTES + 1]));
    }
}
