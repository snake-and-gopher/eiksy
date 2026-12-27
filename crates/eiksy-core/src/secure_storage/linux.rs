//! Retain keyring 3's kernel cache and encrypted Secret Service records.
//! Select the sync backend directly so the unused async stack stays out of Cargo.lock.
use super::KEYRING_SERVICE;
use super::{SecureStorageError, KEYRING_ACCOUNT};

use dbus_secret_service_keyring_store::Store;
use keyring_core::api::CredentialStoreApi;
use std::collections::HashMap;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, SecureStorageError>;
use SecureStorageError::KeyringUnavailable as Unavailable;

pub(crate) struct Entry(keyring::Entry);

impl Entry {
    pub(super) fn new() -> Result<Self> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
            .map(Self)
            .map_err(|_| Unavailable)
    }

    // Connect lazily so cached credentials work in a headless session.
    fn persistent() -> Result<keyring_core::Entry> {
        let attributes = HashMap::from([("target", "default")]);
        Store::new()
            .and_then(|store| store.build(KEYRING_SERVICE, KEYRING_ACCOUNT, Some(&attributes)))
            .map_err(|_| Unavailable)
    }

    pub(crate) fn get_secret(&self) -> Result<Vec<u8>> {
        if let Ok(secret) = self.0.get_secret() {
            return Ok(secret);
        }
        let secret = Self::persistent()?.get_secret().map_err(|_| Unavailable)?;
        self.0.set_secret(&secret).map_err(|_| Unavailable)?;
        Ok(secret)
    }

    pub(crate) fn set_secret(&self, secret: &[u8]) -> Result<()> {
        self.update_cache(secret, || {
            Self::persistent()?
                .set_secret(secret)
                .map_err(|_| Unavailable)
        })
    }

    fn update_cache(&self, secret: &[u8], persist: impl FnOnce() -> Result<()>) -> Result<()> {
        let old = match self.0.get_secret() {
            Ok(bytes) => Some(Zeroizing::new(bytes)),
            Err(keyring::Error::NoEntry) => None,
            Err(_) => return Err(Unavailable),
        };
        self.0.set_secret(secret).map_err(|_| Unavailable)?;
        if let Err(error) = persist() {
            match old {
                Some(bytes) => self.0.set_secret(&bytes),
                None => self.0.delete_credential(),
            }
            .map_err(|_| Unavailable)?;
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn delete_credential(&self) -> Result<()> {
        match self.0.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => (),
            Err(_) => return Err(Unavailable),
        }
        Self::persistent()?
            .delete_credential()
            .map_err(|_| Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an isolated Secret Service populated by CI"]
    fn linux_legacy_secret_service() {
        let entry = Entry(keyring::Entry::new_with_credential(Box::<
            keyring::mock::MockCredential,
        >::default()));
        assert_eq!(entry.get_secret().unwrap(), b"legacy-fixture");
        let updated = [0, 255, 0, 1, 2, 3];
        entry.set_secret(&updated).unwrap();
        entry.0.delete_credential().unwrap();
        assert_eq!(entry.get_secret().unwrap(), updated);
        entry.delete_credential().unwrap();
        assert!(matches!(
            Entry::persistent().unwrap().get_secret(),
            Err(keyring_core::Error::NoEntry)
        ));
    }

    #[test]
    fn cache_rolls_back_when_secret_service_fails() {
        let entry = Entry(keyring::Entry::new_with_credential(Box::<
            keyring::mock::MockCredential,
        >::default()));
        assert!(entry.update_cache(b"new", || Err(Unavailable)).is_err());
        assert!(matches!(entry.0.get_secret(), Err(keyring::Error::NoEntry)));
        entry.update_cache(b"old", || Ok(())).unwrap();
        assert!(entry.update_cache(b"new", || Err(Unavailable)).is_err());
        assert_eq!(entry.get_secret().unwrap(), b"old");
    }
}
