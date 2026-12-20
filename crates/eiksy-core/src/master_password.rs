//! The OS credential store holds a password-encrypted random vault key.
use crate::secure_storage::{MasterKeyProvider, OsKeyring, SecureStorageError};
use argon2::Argon2;
use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use rand::{rngs::OsRng, RngCore};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"EIKSYMP1";
const SIZE: usize = 8 + 16 + 24 + 32 + 16;
type Key = Zeroizing<[u8; 32]>;

#[derive(Clone, Default)]
pub struct PasswordKeyring {
    password: Arc<Mutex<Option<Zeroizing<Vec<u8>>>>>,
}
impl PasswordKeyring {
    pub fn set_password(&self, password: Zeroizing<Vec<u8>>) -> Result<(), SecureStorageError> {
        if password.len() < 8 || password.len() > 1024 {
            return Err(SecureStorageError::InvalidPayload);
        }
        *self
            .password
            .lock()
            .map_err(|_| SecureStorageError::AuthenticationFailed)? = Some(password);
        Ok(())
    }
    pub fn clear(&self) {
        if let Ok(mut password) = self.password.lock() {
            *password = None;
        }
    }
    fn derive(&self, salt: &[u8]) -> Result<Key, SecureStorageError> {
        let password = self
            .password
            .lock()
            .map_err(|_| SecureStorageError::AuthenticationFailed)?;
        let password = password
            .as_ref()
            .ok_or(SecureStorageError::AuthenticationFailed)?;
        let mut key = Zeroizing::new([0; 32]);
        Argon2::default()
            .hash_password_into(password, salt, key.as_mut())
            .map_err(|_| SecureStorageError::AuthenticationFailed)?;
        Ok(key)
    }
    fn wrap(&self, key: &[u8; 32]) -> Result<Vec<u8>, SecureStorageError> {
        let mut salt = [0; 16];
        let mut nonce = [0; 24];
        OsRng.fill_bytes(&mut salt);
        OsRng.fill_bytes(&mut nonce);
        let wrapping = self.derive(&salt)?;
        let cipher = XChaCha20Poly1305::new_from_slice(wrapping.as_ref())
            .map_err(|_| SecureStorageError::InvalidFormat)?;
        let ciphertext = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: key,
                    aad: MAGIC,
                },
            )
            .map_err(|_| SecureStorageError::AuthenticationFailed)?;
        let mut result = MAGIC.to_vec();
        result.extend(salt);
        result.extend(nonce);
        result.extend(ciphertext);
        Ok(result)
    }
    fn unwrap(&self, bytes: &[u8]) -> Result<Key, SecureStorageError> {
        if bytes.len() != SIZE || &bytes[..8] != MAGIC {
            return Err(SecureStorageError::InvalidFormat);
        }
        let wrapping = self.derive(&bytes[8..24])?;
        let cipher = XChaCha20Poly1305::new_from_slice(wrapping.as_ref())
            .map_err(|_| SecureStorageError::InvalidFormat)?;
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(
                    XNonce::from_slice(&bytes[24..48]),
                    Payload {
                        msg: &bytes[48..],
                        aad: MAGIC,
                    },
                )
                .map_err(|_| SecureStorageError::AuthenticationFailed)?,
        );
        Ok(Zeroizing::new(
            plaintext
                .as_slice()
                .try_into()
                .map_err(|_| SecureStorageError::InvalidFormat)?,
        ))
    }
    /// Existing Rust OS-keyring records can be upgraded after successful vault authentication.
    pub fn needs_upgrade(&self) -> Result<bool, SecureStorageError> {
        Ok(OsKeyring::entry()?
            .get_secret()
            .map(Zeroizing::new)
            .map_err(|_| SecureStorageError::KeyringUnavailable)?
            .len()
            == 32)
    }
    pub fn upgrade(&self) -> Result<(), SecureStorageError> {
        if self.needs_upgrade()? {
            let key = OsKeyring.load_key()?;
            self.store_key(&key)?;
        }
        Ok(())
    }
}
impl MasterKeyProvider for PasswordKeyring {
    fn load_key(&self) -> Result<Key, SecureStorageError> {
        let bytes = Zeroizing::new(
            OsKeyring::entry()?
                .get_secret()
                .map_err(|_| SecureStorageError::KeyringUnavailable)?,
        );
        if bytes.len() == 32 {
            // Only through explicit password enrollment; upgrade after verifying the store.
            let _ = self.derive(b"eiksy-enrollment")?;
            Ok(Zeroizing::new(
                bytes
                    .as_slice()
                    .try_into()
                    .map_err(|_| SecureStorageError::InvalidFormat)?,
            ))
        } else {
            self.unwrap(&bytes)
        }
    }
    fn store_key(&self, key: &[u8; 32]) -> Result<(), SecureStorageError> {
        OsKeyring::entry()?
            .set_secret(&self.wrap(key)?)
            .map_err(|_| SecureStorageError::KeyringUnavailable)
    }
    fn delete_key(&self) -> Result<(), SecureStorageError> {
        OsKeyring.delete_key()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encrypted_key_requires_the_correct_password() {
        let provider = PasswordKeyring::default();
        provider
            .set_password(Zeroizing::new(b"correct password".to_vec()))
            .unwrap();
        let key = [42; 32];
        let wrapped = provider.wrap(&key).unwrap();
        assert_eq!(wrapped.len(), SIZE);
        assert_eq!(*provider.unwrap(&wrapped).unwrap(), key);
        provider.clear();
        assert!(provider.unwrap(&wrapped).is_err());
        provider
            .set_password(Zeroizing::new(b"wrong password".to_vec()))
            .unwrap();
        assert!(provider.unwrap(&wrapped).is_err());
    }
}
