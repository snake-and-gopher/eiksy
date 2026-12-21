//! Resolve SSH authentication references at the connection boundary.
//!
//! Persisted profiles contain only opaque secret identifiers. Resolved values
//! live in zeroizing buffers and are intentionally neither Debug nor Clone.

use crate::{
    secure_storage::MasterKeyProvider,
    sessions::{SessionProfile, SshAuthenticationMethod},
    vault::{SecureStorageManager, SecureStorageManagerError},
};
use zeroize::Zeroizing;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshAuthenticationError {
    UnsupportedProtocol,
    InvalidProfile(&'static str),
    Storage(SecureStorageManagerError),
}

impl std::fmt::Display for SshAuthenticationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedProtocol => write!(f, "SSH authentication requires an SSH profile"),
            Self::InvalidProfile(message) => {
                write!(f, "invalid SSH authentication profile: {message}")
            }
            Self::Storage(error) => write!(f, "cannot resolve SSH credential: {error}"),
        }
    }
}

impl std::error::Error for SshAuthenticationError {}

impl From<SecureStorageManagerError> for SshAuthenticationError {
    fn from(value: SecureStorageManagerError) -> Self {
        Self::Storage(value)
    }
}

/// Authentication material prepared for one connection attempt.
///
/// Do not log, serialize, clone, cache, or put this value in session state.
pub enum ResolvedSshAuthentication {
    IdentityFile {
        passphrase: Option<Zeroizing<Vec<u8>>>,
    },
    Agent,
    Password {
        password: Zeroizing<Vec<u8>>,
    },
    PrivateKey {
        private_key: Zeroizing<Vec<u8>>,
        passphrase: Option<Zeroizing<Vec<u8>>>,
    },
    /// Use the current OS Kerberos credentials; no application secret is resolved.
    Gssapi,
}

impl ResolvedSshAuthentication {
    pub fn password_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Password { password } => Some(password.as_slice()),
            _ => None,
        }
    }

    pub fn private_key_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::PrivateKey { private_key, .. } => Some(private_key.as_slice()),
            _ => None,
        }
    }

    pub fn private_key_passphrase_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::PrivateKey { passphrase, .. } | Self::IdentityFile { passphrase } => {
                passphrase.as_ref().map(|value| value.as_slice())
            }
            _ => None,
        }
    }
}

/// Validate a persisted SSH profile without opening the secure store.
pub fn validate_ssh_profile(profile: &SessionProfile) -> Result<(), SshAuthenticationError> {
    if profile.protocol_id != "ssh" {
        return Err(SshAuthenticationError::UnsupportedProtocol);
    }

    match profile.authentication_method {
        SshAuthenticationMethod::Agent => {
            if profile.secret_ref.is_some() || profile.private_key_passphrase_ref.is_some() {
                return Err(SshAuthenticationError::InvalidProfile(
                    "agent authentication must not reference stored secrets",
                ));
            }
        }
        SshAuthenticationMethod::Password => {
            validate_reference(profile.secret_ref.as_deref())?;
            if profile.private_key_passphrase_ref.is_some() {
                return Err(SshAuthenticationError::InvalidProfile(
                    "password authentication cannot have a key passphrase reference",
                ));
            }
        }
        SshAuthenticationMethod::PrivateKey => {
            if profile.secret_ref.is_some() || !profile.options.contains_key("ssh.identity_file.0")
            {
                validate_reference(profile.secret_ref.as_deref())?;
            }
            if let Some(reference) = profile.private_key_passphrase_ref.as_deref() {
                validate_reference(Some(reference))?;
            }
        }
        SshAuthenticationMethod::Gssapi => {
            if profile.secret_ref.is_some() || profile.private_key_passphrase_ref.is_some() {
                return Err(SshAuthenticationError::InvalidProfile(
                    "GSSAPI authentication must use the operating-system credential cache, not stored secrets",
                ));
            }
        }
    }

    Ok(())
}

/// Resolve credentials immediately before an SSH connection attempt.
///
/// This function performs no network operations. The returned value is the
/// short-lived handoff to the future SSH transport adapter.
pub fn resolve_ssh_authentication<K: MasterKeyProvider + Clone>(
    profile: &SessionProfile,
    storage: &SecureStorageManager<K>,
) -> Result<ResolvedSshAuthentication, SshAuthenticationError> {
    validate_ssh_profile(profile)?;

    match profile.authentication_method {
        SshAuthenticationMethod::Agent => Ok(ResolvedSshAuthentication::Agent),
        SshAuthenticationMethod::Password => {
            let reference = profile.secret_ref.as_deref().expect("validated reference");
            let password =
                storage
                    .get_secret(reference)?
                    .ok_or(SshAuthenticationError::InvalidProfile(
                        "password secret reference does not exist",
                    ))?;
            Ok(ResolvedSshAuthentication::Password { password })
        }
        SshAuthenticationMethod::Gssapi => Ok(ResolvedSshAuthentication::Gssapi),
        SshAuthenticationMethod::PrivateKey => {
            let passphrase = match profile.private_key_passphrase_ref.as_deref() {
                Some(reference) => Some(storage.get_secret(reference)?.ok_or(
                    SshAuthenticationError::InvalidProfile(
                        "private-key passphrase reference does not exist",
                    ),
                )?),
                None => None,
            };
            let Some(reference) = profile.secret_ref.as_deref() else {
                return Ok(ResolvedSshAuthentication::IdentityFile { passphrase });
            };
            let private_key =
                storage
                    .get_secret(reference)?
                    .ok_or(SshAuthenticationError::InvalidProfile(
                        "private-key secret reference does not exist",
                    ))?;
            Ok(ResolvedSshAuthentication::PrivateKey {
                private_key,
                passphrase,
            })
        }
    }
}

fn validate_reference(reference: Option<&str>) -> Result<(), SshAuthenticationError> {
    let Some(reference) = reference else {
        return Err(SshAuthenticationError::InvalidProfile(
            "required secret reference is missing",
        ));
    };
    if reference.is_empty()
        || reference.len() > 128
        || !reference
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
    {
        return Err(SshAuthenticationError::InvalidProfile(
            "secret reference contains invalid characters",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        secure_storage::{MasterKeyProvider, SecureStorageError},
        sessions::SshAuthenticationMethod,
        vault::SecureStorageManager,
    };
    use std::{
        fs,
        path::PathBuf,
        sync::{Arc, Mutex},
        time::{SystemTime, UNIX_EPOCH},
    };
    use zeroize::Zeroize;

    const KEY_LEN: usize = 32;

    #[derive(Clone, Default)]
    struct TestKeyring(Arc<Mutex<Option<[u8; KEY_LEN]>>>);

    impl MasterKeyProvider for TestKeyring {
        fn load_key(&self) -> Result<Zeroizing<[u8; KEY_LEN]>, SecureStorageError> {
            self.0
                .lock()
                .unwrap()
                .as_ref()
                .copied()
                .map(Zeroizing::new)
                .ok_or(SecureStorageError::KeyringUnavailable)
        }

        fn store_key(&self, key: &[u8; KEY_LEN]) -> Result<(), SecureStorageError> {
            *self.0.lock().unwrap() = Some(*key);
            Ok(())
        }

        fn delete_key(&self) -> Result<(), SecureStorageError> {
            if let Some(mut key) = self.0.lock().unwrap().take() {
                key.zeroize();
            }
            Ok(())
        }
    }

    fn temp_dir() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("eiksy-ssh-auth-{}-{nonce}", std::process::id()))
    }

    fn profile(method: SshAuthenticationMethod) -> SessionProfile {
        SessionProfile {
            id: "prod".into(),
            protocol_id: "ssh".into(),
            host: "example.net".into(),
            port: 22,
            username: "deploy".into(),
            authentication_method: method,
            ..SessionProfile::default()
        }
    }

    #[test]
    fn resolves_password_only_when_store_is_unlocked() {
        let directory = temp_dir();
        let mut storage = SecureStorageManager::new(&directory, TestKeyring::default());
        storage.initialize().unwrap();
        storage
            .set_secret("ssh:prod:password", b"secret-password")
            .unwrap();

        let mut saved = profile(SshAuthenticationMethod::Password);
        saved.secret_ref = Some("ssh:prod:password".into());

        let resolved = resolve_ssh_authentication(&saved, &storage).unwrap();
        assert_eq!(
            resolved.password_bytes(),
            Some(b"secret-password".as_slice())
        );
        let serialized = serde_json::to_string(&saved).unwrap();
        assert!(!serialized.contains("secret-password"));

        storage.lock();
        assert!(matches!(
            resolve_ssh_authentication(&saved, &storage),
            Err(SshAuthenticationError::Storage(
                SecureStorageManagerError::Locked
            ))
        ));
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn resolves_private_key_and_optional_passphrase_separately() {
        let directory = temp_dir();
        let mut storage = SecureStorageManager::new(&directory, TestKeyring::default());
        storage.initialize().unwrap();
        storage.set_secret("ssh:prod:key", b"PRIVATE KEY").unwrap();
        storage
            .set_secret("ssh:prod:passphrase", b"key phrase")
            .unwrap();

        let mut saved = profile(SshAuthenticationMethod::PrivateKey);
        saved.secret_ref = Some("ssh:prod:key".into());
        saved.private_key_passphrase_ref = Some("ssh:prod:passphrase".into());

        let resolved = resolve_ssh_authentication(&saved, &storage).unwrap();
        assert_eq!(
            resolved.private_key_bytes(),
            Some(b"PRIVATE KEY".as_slice())
        );
        assert_eq!(
            resolved.private_key_passphrase_bytes(),
            Some(b"key phrase".as_slice())
        );
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn agent_authentication_needs_no_secret_store() {
        let directory = temp_dir();
        let storage = SecureStorageManager::new(&directory, TestKeyring::default());
        let resolved =
            resolve_ssh_authentication(&profile(SshAuthenticationMethod::Agent), &storage).unwrap();
        assert!(matches!(resolved, ResolvedSshAuthentication::Agent));
        assert!(!directory.exists());
    }

    #[test]
    fn gssapi_uses_os_credentials_without_opening_secret_store() {
        let directory = temp_dir();
        let storage = SecureStorageManager::new(&directory, TestKeyring::default());
        let resolved =
            resolve_ssh_authentication(&profile(SshAuthenticationMethod::Gssapi), &storage)
                .unwrap();
        assert!(matches!(resolved, ResolvedSshAuthentication::Gssapi));
        assert!(!directory.exists());
    }

    #[test]
    fn gssapi_rejects_application_secret_references() {
        let mut saved = profile(SshAuthenticationMethod::Gssapi);
        saved.secret_ref = Some("ssh:prod:password".into());
        assert!(matches!(
            validate_ssh_profile(&saved),
            Err(SshAuthenticationError::InvalidProfile(_))
        ));
    }

    #[test]
    fn rejects_missing_or_malformed_secret_references() {
        let mut saved = profile(SshAuthenticationMethod::Password);
        assert!(matches!(
            validate_ssh_profile(&saved),
            Err(SshAuthenticationError::InvalidProfile(_))
        ));
        saved.secret_ref = Some("../outside".into());
        assert!(matches!(
            validate_ssh_profile(&saved),
            Err(SshAuthenticationError::InvalidProfile(_))
        ));
    }

    #[test]
    fn rejects_missing_secret_in_unlocked_store() {
        let directory = temp_dir();
        let mut storage = SecureStorageManager::new(&directory, TestKeyring::default());
        storage.initialize().unwrap();
        let mut saved = profile(SshAuthenticationMethod::Password);
        saved.secret_ref = Some("ssh:missing".into());
        assert!(matches!(
            resolve_ssh_authentication(&saved, &storage),
            Err(SshAuthenticationError::InvalidProfile(_))
        ));
        let _ = fs::remove_dir_all(directory);
    }
}
