//! API keys live in the operating system's keychain and nowhere else: not in settings, not in
//! logs, not in a file of ours.

use crate::{KeyStore, Provider, Secret};

/// The keychain item's service name.
pub const SERVICE: &str = "Gradespace Write";

fn account(provider: Provider) -> String {
    format!("assistant-{}", provider.id())
}

fn entry(provider: Provider) -> Result<keyring_core::Entry, String> {
    keyring::Entry::store_status().as_ref().map_err(ToString::to_string)?;
    keyring_core::Entry::new(SERVICE, &account(provider)).map_err(|e| e.to_string())
}

/// The saved key for `provider`, or `None` when there is none.
pub fn read(provider: Provider) -> Result<Option<Secret>, String> {
    match entry(provider)?.get_password() {
        Ok(value) => Ok(Some(Secret::new(value)).filter(|s| !s.is_empty())),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Saves `key` for `provider`, replacing any earlier one.
pub fn store(provider: Provider, key: &Secret) -> Result<(), String> {
    if key.is_empty() {
        return Err("The key is empty.".to_owned());
    }
    entry(provider)?.set_password(key.expose()).map_err(|e| e.to_string())
}

/// Removes the saved key for `provider`. Removing one that is not there is not an error.
pub fn remove(provider: Provider) -> Result<(), String> {
    match entry(provider)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// The operating system's keychain.
#[derive(Debug, Clone, Copy, Default)]
pub struct Keychain;

impl KeyStore for Keychain {
    fn read(&self, provider: Provider) -> Result<Option<Secret>, String> {
        read(provider)
    }

    fn store(&self, provider: Provider, key: &Secret) -> Result<(), String> {
        store(provider, key)
    }

    fn remove(&self, provider: Provider) -> Result<(), String> {
        remove(provider)
    }
}
