//! API keys live in the operating system's keychain and nowhere else: not in settings, not in
//! logs, not in a file of ours.

use crate::{Provider, Secret};

/// The keychain item's service name.
pub const SERVICE: &str = "Gradespace Video";

fn entry(provider: Provider) -> Result<keyring_core::Entry, String> {
    keyring::Entry::store_status().as_ref().map_err(ToString::to_string)?;
    keyring_core::Entry::new(SERVICE, &format!("generate-{}", provider.id())).map_err(|e| e.to_string())
}

/// The saved key, or `None` when there is none.
pub fn read(provider: Provider) -> Result<Option<Secret>, String> {
    match entry(provider)?.get_password() {
        Ok(value) => Ok(Some(Secret::new(value)).filter(|s| !s.is_empty())),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Saves a key, replacing any earlier one.
pub fn store(provider: Provider, key: &Secret) -> Result<(), String> {
    if key.is_empty() {
        return Err("The key is empty.".into());
    }
    entry(provider)?.set_password(key.expose()).map_err(|e| e.to_string())
}

/// Removes the saved key. Removing one that is not there is not an error.
pub fn remove(provider: Provider) -> Result<(), String> {
    match entry(provider)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
