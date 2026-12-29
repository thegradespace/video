//! The Claude key lives in the operating system's keychain and nowhere else: not in settings, not
//! in logs, not in a file of ours.

use crate::Secret;

/// The keychain item's service name, shared with the Generate panel's keys.
pub const SERVICE: &str = "Gradespace Video";
const ACCOUNT: &str = "assistant-claude";

fn entry() -> Result<keyring_core::Entry, String> {
    keyring::Entry::store_status().as_ref().map_err(ToString::to_string)?;
    keyring_core::Entry::new(SERVICE, ACCOUNT).map_err(|e| e.to_string())
}

/// The saved key, or `None` when there is none.
pub fn read() -> Result<Option<Secret>, String> {
    match entry()?.get_password() {
        Ok(value) => Ok(Some(Secret::new(value)).filter(|s| !s.is_empty())),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Saves the key, replacing any earlier one.
pub fn store(key: &Secret) -> Result<(), String> {
    if key.is_empty() {
        return Err("The key is empty.".to_owned());
    }
    entry()?.set_password(key.expose()).map_err(|e| e.to_string())
}

/// Removes the saved key. Removing one that is not there is not an error.
pub fn remove() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
