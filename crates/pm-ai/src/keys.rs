//! API key storage in the OS credential store (AI-05) via the `keyring` crate:
//! Windows Credential Manager, macOS/iOS Keychain, Linux kernel keyutils.
//! `ANTHROPIC_API_KEY` is read as a fallback. Keys are never logged.

use crate::config::ApiKey;
use crate::error::AiError;

const SERVICE: &str = "PageMaker AI";
const USER: &str = "anthropic-api-key";

fn entry() -> Result<keyring::Entry, AiError> {
    keyring::Entry::new(SERVICE, USER)
        .map_err(|e| AiError::Io(format!("credential store unavailable: {e}")))
}

/// Save the key in the OS credential store.
pub fn store_api_key(key: &ApiKey) -> Result<(), AiError> {
    entry()?
        .set_password(key.expose())
        .map_err(|e| AiError::Io(format!("could not save the API key: {e}")))
}

/// The stored key, else `ANTHROPIC_API_KEY`, else `None`.
pub fn load_api_key() -> Option<ApiKey> {
    let stored = entry()
        .ok()
        .and_then(|e| e.get_password().ok())
        .map(ApiKey::new)
        .filter(|k| !k.is_empty());
    stored.or_else(|| {
        std::env::var("ANTHROPIC_API_KEY")
            .ok()
            .map(ApiKey::new)
            .filter(|k| !k.is_empty())
    })
}

/// Where [`load_api_key`] would find a key, for the settings panel.
pub fn key_source() -> Option<&'static str> {
    if entry().ok().and_then(|e| e.get_password().ok()).is_some() {
        Some("system credential store")
    } else if std::env::var("ANTHROPIC_API_KEY").is_ok_and(|k| !k.trim().is_empty()) {
        Some("ANTHROPIC_API_KEY environment variable")
    } else {
        None
    }
}

/// Remove the stored key (no error if there was none).
pub fn delete_api_key() -> Result<(), AiError> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(AiError::Io(format!("could not remove the API key: {e}"))),
    }
}
